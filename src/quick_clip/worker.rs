//! One serial owner of the database. The GPUI thread receives committed snapshots
//! and individual edit acknowledgements, never a Connection or a pending write.
use super::native;
use chrono::Utc;
use snip_core::{
    clip_history::{Content, Edit, Shelf, Store},
    config::QuickClipConfig,
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError, SyncSender},
    },
    time::{Duration, Instant},
};

pub(super) type Finished = async_channel::Receiver<bool>;
pub(super) type Updates = async_channel::Receiver<Result<Shelf, &'static str>>;
enum Request {
    Refresh(QuickClipConfig),
    Edit(Edit, Option<u64>, async_channel::Sender<anyhow::Result<()>>),
}

pub(super) struct Worker {
    requests: SyncSender<Request>,
    clear_on_stop: Arc<AtomicBool>,
}

impl Worker {
    pub(super) fn start(
        config: QuickClipConfig,
        previous: Option<Finished>,
    ) -> std::io::Result<(Self, Updates, Finished)> {
        let (requests, rx) = mpsc::sync_channel(16);
        let (updates, output) = async_channel::bounded(1);
        let (done, finished) = async_channel::bounded(1);
        let clear_on_stop = Arc::new(AtomicBool::new(false));
        let clear = clear_on_stop.clone();
        // Never import the clipboard contents that predate enabling the feature.
        let baseline = native::sequence();
        std::thread::Builder::new().name("clipboard-store".into()).spawn(move || {
            // A quick disable/enable must wait for the old transaction to finish.
            if let Some(previous) = previous { let _ = previous.recv_blocking(); }
            let success = match Store::open_local(&config,Utc::now()) {
                Ok(store) => monitor(store,config,baseline,rx,&updates,&clear,&System),
                Err(_) => {
                    let _ = updates.force_send(Err("剪贴板数据库或旧版常用文件无法读取，已停止记录。请检查文件及目录权限后重启。"));
                    false
                }
            };
            let _ = done.try_send(success);
        })?;
        Ok((
            Self {
                requests,
                clear_on_stop,
            },
            output,
            finished,
        ))
    }

    pub(super) fn disable(&self) {
        self.clear_on_stop.store(true, Ordering::Release);
    }
    pub(super) fn edit(&self, edit: Edit) -> Option<async_channel::Receiver<anyhow::Result<()>>> {
        let (tx, rx) = async_channel::bounded(1);
        let clear_version = matches!(edit, Edit::Clear).then(native::sequence);
        self.requests
            .try_send(Request::Edit(edit, clear_version, tx))
            .ok()?;
        Some(rx)
    }
    pub(super) fn refresh(&self, config: QuickClipConfig) {
        let _ = self.requests.try_send(Request::Refresh(config));
    }
}

trait Clipboard {
    fn sequence(&self) -> u64;
    fn snapshot(&self, version: u64) -> anyhow::Result<Option<Content>>;
}
struct System;
impl Clipboard for System {
    fn sequence(&self) -> u64 {
        native::sequence()
    }
    fn snapshot(&self, version: u64) -> anyhow::Result<Option<Content>> {
        native::snapshot(version)
    }
}

fn monitor(
    mut store: Store,
    mut config: QuickClipConfig,
    mut seen: u64,
    rx: mpsc::Receiver<Request>,
    updates: &async_channel::Sender<Result<Shelf, &'static str>>,
    clear: &AtomicBool,
    board: &impl Clipboard,
) -> bool {
    let publish = |store: &Store| {
        let _ = updates.force_send(Ok(store.shelf().clone()));
    };
    publish(&store);
    let mut checked = Instant::now();
    let mut failures = 0;
    let mut storage_failed = false;
    loop {
        let request = rx.recv_timeout(Duration::from_millis(220));
        let exiting = matches!(request, Err(RecvTimeoutError::Disconnected));
        match request {
            Ok(Request::Edit(edit, clear_version, reply)) => {
                let result = store.edit(edit);
                if result.is_ok() {
                    // Do not reinsert an unobserved copy made just before Clear.
                    if let Some(cleared) = clear_version {
                        seen = cleared;
                    }
                    publish(&store);
                }
                let _ = reply.try_send(result);
                continue;
            }
            Ok(Request::Refresh(settings)) => config = settings,
            Err(RecvTimeoutError::Timeout)
                if checked.elapsed() < Duration::from_secs(60) && board.sequence() == seen =>
            {
                continue;
            }
            Err(_) => {}
        }
        if clear.load(Ordering::Acquire) {
            if exiting {
                return store.edit(Edit::Clear).is_ok();
            }
            continue;
        }
        let version = board.sequence();
        checked = Instant::now();
        let now = Utc::now();
        let result = if seen == version {
            store.prune(&config, now)
        } else {
            match board.snapshot(version) {
                Ok(Some(item)) => store.record(item, &config, now),
                Ok(None) => store.prune(&config, now),
                Err(_) if !exiting && failures < 3 => {
                    failures += 1;
                    continue;
                }
                Err(_) => Ok(false),
            }
        };
        match result {
            Ok(changed) => {
                if changed || storage_failed {
                    publish(&store);
                }
                storage_failed = false;
                seen = version;
                failures = 0;
            }
            Err(_) => {
                if !storage_failed {
                    storage_failed = true;
                    let _ =
                        updates.force_send(Err("剪贴板历史写入失败，请检查可用空间和目录权限。"));
                }
                failures += 1;
                if failures >= 3 {
                    seen = version;
                    failures = 0;
                }
            }
        }
        if exiting {
            return true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    struct FakeBoard(AtomicU64);
    impl Clipboard for FakeBoard {
        fn sequence(&self) -> u64 {
            self.0.load(Ordering::Acquire)
        }
        fn snapshot(&self, version: u64) -> anyhow::Result<Option<Content>> {
            match version {
                1 => panic!("the pre-existing clipboard must not be read"),
                2 => Ok(Some(Content::Text("第一条".into()))),
                3 => Ok(None), // native privacy marker
                4 => Ok(Some(Content::Image(image::RgbaImage::new(48, 32)))),
                _ => unreachable!(),
            }
        }
    }

    #[test]
    fn worker_drains_edits_and_collects_the_last_change_before_quit() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let config = QuickClipConfig::default();
        let open = || {
            Store::open(
                &dir.path().join("data"),
                &dir.path().join("legacy"),
                &config,
                Utc::now(),
            )
        };
        let store = open()?;
        let (tx, rx) = mpsc::sync_channel(8);
        let (publish, updates) = async_channel::bounded(1);
        let worker_config = config.clone();
        let board = Arc::new(FakeBoard(AtomicU64::new(1)));
        let source = board.clone();
        let thread = std::thread::spawn(move || {
            monitor(
                store,
                worker_config,
                1,
                rx,
                &publish,
                &AtomicBool::new(false),
                &*source,
            )
        });
        assert!(updates.recv_blocking()?.unwrap().history().len() == 0);
        board.0.store(2, Ordering::Release);
        tx.send(Request::Refresh(config.clone())).unwrap();
        let copied = updates.recv_blocking()?.unwrap();
        assert_eq!(copied.history().len(), 1);
        let (reply, done) = async_channel::bounded(1);
        board.0.store(3, Ordering::Release);
        tx.send(Request::Refresh(config.clone())).unwrap();
        tx.send(Request::Edit(Edit::Favorite(1), None, reply))
            .unwrap();
        done.recv_blocking()??;
        board.0.store(4, Ordering::Release);
        drop(tx);
        assert!(thread.join().unwrap());
        let restored = open()?;
        assert_eq!(restored.shelf().history().len(), 2);
        assert!(
            matches!(&restored.shelf().history().next().unwrap().content,
            Content::Image(img) if img.dimensions()==(48,32))
        );
        assert!(restored.shelf().favorites[0].matches("第一条"));
        Ok(())
    }

    #[test]
    fn clear_and_disable_leave_only_favorites_on_disk() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let config = QuickClipConfig::default();
        let open = || {
            Store::open(
                &dir.path().join("data"),
                &dir.path().join("legacy"),
                &config,
                Utc::now(),
            )
        };
        for disable in [false, true] {
            let mut store = open()?;
            store.record(Content::Text("saved".into()), &config, Utc::now())?;
            store.edit(Edit::Favorite(1))?;
            store.record(Content::Text("remove".into()), &config, Utc::now())?;
            let (tx, rx) = mpsc::sync_channel(2);
            let (updates, _) = async_channel::bounded(1);
            if !disable {
                let (reply, _) = async_channel::bounded(1);
                tx.send(Request::Edit(Edit::Clear, Some(2), reply)).unwrap();
            }
            drop(tx);
            assert!(monitor(
                store,
                config.clone(),
                1,
                rx,
                &updates,
                &AtomicBool::new(disable),
                &FakeBoard(AtomicU64::new(2))
            ));
            let data = open()?;
            assert_eq!(data.shelf().history().len(), 0);
            assert_eq!(data.shelf().favorites.len(), 1);
        }
        Ok(())
    }
}
