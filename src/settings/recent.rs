use super::*;
use snip_core::{history::History, ocr::Cancellation};
use std::{
    cmp::Reverse,
    collections::BinaryHeap,
    path::{Path, PathBuf},
};

const LIMIT: usize = 30;

#[derive(Default)]
pub(super) struct Recent {
    pub(super) folder: bool,
    files: Vec<PathBuf>,
    source: PathBuf,
    message: &'static str,
    task: Option<Task<()>>,
    cancel: Cancellation,
}

impl Drop for Recent {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

fn supported(path: &Path) -> bool {
    path.extension().is_some_and(|ext| {
        ["png", "jpg", "jpeg", "gif"]
            .iter()
            .any(|s| ext.eq_ignore_ascii_case(s))
    })
}

fn indexed(index: &Path, limit: usize, cancel: &Cancellation) -> std::io::Result<Vec<PathBuf>> {
    Ok(History::load(index)?
        .entries
        .into_iter()
        .take(limit)
        .take_while(|_| !cancel.cancelled())
        .map(|entry| entry.path)
        .filter(|path| supported(path) && path.is_file())
        .take(LIMIT)
        .collect())
}

// Keep the folder browser for older exports that predate the index. Bound memory
// even when the save directory is the user's entire photo library.
fn directory(path: &Path, cancel: &Cancellation) -> std::io::Result<Vec<PathBuf>> {
    let mut recent = BinaryHeap::new();
    for entry in std::fs::read_dir(path)?
        .take_while(|_| !cancel.cancelled())
        .flatten()
    {
        let path = entry.path();
        if !supported(&path) {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        recent.push(Reverse((meta.modified().ok(), path)));
        if recent.len() > LIMIT {
            recent.pop();
        }
    }
    Ok(recent
        .into_sorted_vec()
        .into_iter()
        .map(|Reverse((_, path))| path)
        .collect())
}

impl Settings {
    pub(super) fn on_file_saved(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let path = cx.global::<Runtime>().config.save_directory.clone();
        // A late file picker must not overwrite a directory the user is editing.
        if path != self.baseline.save_directory
            && self.save_path.read(cx).value().as_str()
                == self.baseline.save_directory.to_string_lossy()
        {
            self.baseline.save_directory = path.clone();
            self.save_path.update(cx, |i, cx| {
                i.set_value(path.to_string_lossy().into_owned(), w, cx)
            });
        }
        if self.section == 8 {
            self.reload_recent(cx);
        }
    }

    pub(super) fn reload_recent(&mut self, cx: &mut Context<Self>) {
        let folder = self.recent.folder;
        let config = &cx.global::<Runtime>().config;
        let path = if folder {
            config.save_directory.clone()
        } else {
            self.config_path.with_file_name("history.toml")
        };
        let limit = config.history_limit;
        if self.recent.source != path {
            self.recent.files.clear();
            self.recent.source = path.clone();
        }
        self.recent.message = "正在读取…";
        // Replacing the task cancels delivery from an older directory or tab.
        std::mem::take(&mut self.recent.cancel).cancel();
        let cancel = self.recent.cancel.clone();
        self.recent.task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if crate::is_docs_demo() {
                        Ok(Vec::new())
                    } else if folder {
                        directory(&path, &cancel)
                    } else {
                        indexed(&path, limit, &cancel)
                    }
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.recent.message = match &result {
                    Err(_) if !folder => "无法读取历史索引，已保留原文件。可切换到「当前目录」。",
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                        "无法打开保存目录，请检查路径和读取权限。"
                    }
                    _ if folder => "保存目录中还没有可贴到桌面的图片。",
                    _ => "暂无保存记录。旧文件可在「当前目录」中查看。",
                };
                v.recent.files = result.unwrap_or_default();
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn recent_files(&self, cx: &mut Context<Self>) -> Div {
        let mut list = div()
            .v_flex()
            .mt_3()
            .gap_1()
            .child(div().h_flex().gap_1().mb_1().children(
                [(false, "最近保存"), (true, "当前目录")].map(|(folder, title)| {
                    Button::new(title)
                        .small()
                        .label(title)
                        .selected(self.recent.folder == folder)
                        .on_click(cx.listener(move |v, _, _, cx| {
                            v.recent.folder = folder;
                            v.reload_recent(cx);
                        }))
                }),
            ));
        if self.recent.files.is_empty() {
            return list.child(crate::ui::detail(cx).child(self.recent.message));
        }
        for (i, path) in self.recent.files.iter().cloned().enumerate() {
            let label = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let tip = format!("贴到桌面 · {}", path.display());
            list = list.child(
                Button::new(("history", i))
                    .ghost()
                    .w_full()
                    .accessibility_label(tip.clone())
                    .tooltip(tip)
                    .child(div().flex_1().min_w_0().text_ellipsis().child(label))
                    .on_click(move |_, _, cx| {
                        let path = path.clone();
                        let tx = cx.global::<Runtime>().tx.clone();
                        std::thread::spawn(move || {
                            let event = match image::open(&path) {
                                Ok(i) => {
                                    let prepared = app::PreparedImage::new(std::sync::Arc::new(
                                        i.into_rgba8(),
                                    ));
                                    if path
                                        .extension()
                                        .is_some_and(|e| e.eq_ignore_ascii_case("gif"))
                                    {
                                        app::Event::AnimatedPin(
                                            prepared,
                                            crate::animation::Source::file(path),
                                        )
                                    } else {
                                        app::Event::Pin(prepared, None)
                                    }
                                }
                                Err(e) => app::Event::Status(e.to_string()),
                            };
                            let _ = tx.send_blocking(event);
                        });
                    }),
            );
        }
        list
    }
}

#[cfg(test)]
mod tests {
    use super::{History, LIMIT, Path, Runtime, directory, indexed};
    use gpui_kit::TestAppContext;
    use snip_core::history::Entry;
    use std::fs;

    #[test]
    fn directory_limits_results_by_modification_time_and_ignores_non_images() {
        let temp = tempfile::tempdir().unwrap();
        for n in 0..36 {
            let f = fs::File::create(temp.path().join(format!("{:02}.PNG", 35 - n))).unwrap();
            f.set_modified(
                std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000 + n * 10),
            )
            .unwrap();
        }
        fs::create_dir(temp.path().join("fake.gif")).unwrap();
        fs::write(temp.path().join("notes.txt"), b"").unwrap();
        let paths = directory(temp.path(), &Default::default()).unwrap();
        assert_eq!(paths.len(), LIMIT);
        assert!(paths[0].ends_with("00.PNG"));
        assert!(paths[29].ends_with("29.PNG"));
    }

    #[gpui_kit::test]
    fn history_tracks_cross_folder_gifs_and_skips_removed_files(cx: &mut TestAppContext) {
        let (handle, view, dir) = super::super::tests::fixture(cx);
        let index = dir.path().join("history.toml");
        let folder = dir.path().join("second");
        fs::create_dir(&folder).unwrap();
        let shot = dir.path().join("shot.png");
        let gif = folder.join("animation.GIF");
        let record = |path: &Path| {
            fs::write(path, b"").unwrap();
            History::record_saved(
                &index,
                Entry {
                    path: path.into(),
                    created: "test".into(),
                },
                100,
            )
            .unwrap();
        };
        record(&shot);
        cx.update(|cx| view.update(cx, |v, cx| v.show_section(8, cx)));
        cx.run_until_parked();
        cx.update(|cx| assert_eq!(view.read(cx).recent.files, std::slice::from_ref(&shot)));
        record(&gif);
        cx.update(|cx| {
            cx.global_mut::<Runtime>().config.save_directory = folder.clone();
            cx.set_global(crate::save::Saved);
        });
        cx.run_until_parked();
        cx.update(|cx| {
            let v = view.read(cx);
            assert_eq!(v.recent.files, [gif.clone(), shot.clone()]);
            assert_eq!(
                v.save_path.read(cx).value().as_str(),
                folder.to_string_lossy()
            );
            handle
                .update(cx, |_, w, cx| {
                    let _ = w.draw(cx);
                })
                .unwrap();
        });
        fs::remove_file(&shot).unwrap();
        assert_eq!(indexed(&index, 100, &Default::default()).unwrap(), [gif]);
        assert!(indexed(&index, 0, &Default::default()).unwrap().is_empty());
        cx.update(|cx| {
            view.update(cx, |v, cx| {
                v.recent.folder = true;
                v.reload_recent(cx);
                assert!(v.recent.files.is_empty());
                v.show_section(0, cx);
            })
        });
        cx.run_until_parked();
        cx.update(|cx| assert!(view.read(cx).recent.files.is_empty()));
    }
}
