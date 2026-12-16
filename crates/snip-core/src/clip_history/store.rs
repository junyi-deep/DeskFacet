//! One SQLite connection owned by the clipboard worker. Payloads are immutable:
//! recopying, reordering and pinning only change small index rows.
use super::{BUDGET, Content, Edit, Entry, FAVORITE_CAPACITY, Shelf, TEXT_LIMIT};
use crate::config::QuickClipConfig;
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Utc};
use image::RgbaImage;
use rusqlite::{Connection, OpenFlags, Transaction, limits::Limit, params};
use std::{collections::HashSet, fs, path::Path, sync::Arc, time::Duration};

const SCHEMA: &str = "
    CREATE TABLE items (
        id INTEGER PRIMARY KEY CHECK(id > 0),
        width INTEGER NOT NULL,
        height INTEGER NOT NULL,
        data BLOB NOT NULL
    ) STRICT;
    CREATE TABLE history (
        seq INTEGER PRIMARY KEY,
        item INTEGER NOT NULL UNIQUE REFERENCES items(id),
        copied TEXT NOT NULL
    ) STRICT;
    CREATE TABLE favorites (
        position INTEGER PRIMARY KEY,
        item INTEGER NOT NULL UNIQUE REFERENCES items(id)
    ) STRICT;
    PRAGMA user_version = 1;
";

pub struct Store {
    db: Connection,
    shelf: Shelf,
}

impl Store {
    pub fn open_local(config: &QuickClipConfig, now: DateTime<Utc>) -> Result<Self> {
        let legacy = crate::config::Config::path().with_file_name("favorites.v1");
        let path = dirs::data_local_dir()
            .context("无法定位本机数据目录")?
            .join("DeskFacet")
            .join("clipboard.sqlite3");
        Self::open(&path, &legacy, config, now)
    }

    pub fn open(
        path: &Path,
        legacy: &Path,
        config: &QuickClipConfig,
        now: DateTime<Utc>,
    ) -> Result<Self> {
        let parent = path.parent().context("剪贴板数据库缺少父目录")?;
        fs::create_dir_all(parent)?;
        if !path.try_exists()? {
            // Create privately before SQLite opens the file, including on shared Macs.
            tempfile::NamedTempFile::new_in(parent)?
                .persist_noclobber(path)
                .map_err(|e| e.error)?;
        }
        let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        db.busy_timeout(Duration::from_millis(500))?;
        db.set_limit(Limit::SQLITE_LIMIT_LENGTH, (BUDGET + 1024) as i32)?;
        db.execute_batch(
            "PRAGMA trusted_schema=OFF; PRAGMA foreign_keys=ON;
            PRAGMA secure_delete=ON; PRAGMA synchronous=FULL; PRAGMA temp_store=MEMORY;",
        )?;
        let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        ensure!(
            matches!(version, 0 | 1),
            "剪贴板数据库版本不受支持，请升级 DeskFacet"
        );
        if version == 0 {
            let empty: bool =
                db.query_row("SELECT NOT EXISTS(SELECT 1 FROM sqlite_schema)", [], |r| {
                    r.get(0)
                })?;
            ensure!(empty, "无法识别剪贴板数据库");
            db.execute_batch("PRAGMA auto_vacuum=FULL;")?;
            let previous = Shelf::load_legacy(legacy)?;
            let tx = db.transaction()?;
            tx.execute_batch(SCHEMA)?;
            for entry in &previous.favorites {
                insert_item(&tx, entry)?;
            }
            save_favorites(&tx, &previous)?;
            tx.commit()?;
            // Only retire a successfully imported legacy file. user_version prevents
            // re-import if a read-only backup survives or an old build recreates it.
            if !previous.favorites.is_empty() && fs::remove_file(legacy).is_err() {
                tracing::warn!("旧版常用内容已导入，未能移除旧文件");
            }
        }
        let shelf = read_shelf(&db)?;
        let mut store = Self { db, shelf };
        store.prune(config, now)?;
        Ok(store)
    }

    pub fn shelf(&self) -> &Shelf {
        &self.shelf
    }

    pub fn record(
        &mut self,
        content: Content,
        config: &QuickClipConfig,
        now: DateTime<Utc>,
    ) -> Result<bool> {
        if !content.valid() {
            return Ok(false);
        }
        let mut next = self.shelf.clone();
        let changed = next.record(content, config, now);
        let (entry, _) = next.history.first().context("剪贴板历史容量无效")?;
        let tx = self.db.transaction()?;
        if entry.id > self.shelf.next {
            insert_item(&tx, entry)?;
        }
        // A new sequence is required even for equal timestamps or a backwards clock.
        tx.execute(
            "INSERT OR REPLACE INTO history(item,copied) VALUES(?1,?2)",
            params![i64::try_from(entry.id)?, now.to_rfc3339()],
        )?;
        let added = self.shelf.history().all(|e| e.id != entry.id);
        if next.history.len() < self.shelf.history.len() + usize::from(added) {
            remove_pruned(&tx, &self.shelf, &next)?;
        }
        tx.commit()?;
        self.shelf = next;
        Ok(changed)
    }

    pub fn prune(&mut self, config: &QuickClipConfig, now: DateTime<Utc>) -> Result<bool> {
        let mut next = self.shelf.clone();
        if !next.prune(config, now) {
            return Ok(false);
        }
        let tx = self.db.transaction()?;
        remove_pruned(&tx, &self.shelf, &next)?;
        tx.commit()?;
        self.shelf = next;
        Ok(true)
    }

    pub fn edit(&mut self, edit: Edit) -> Result<()> {
        let mut next = self.shelf.clone();
        next.edit(edit)?;
        let tx = self.db.transaction()?;
        match edit {
            Edit::Clear => {
                tx.execute_batch(
                    "DELETE FROM history;
                    DELETE FROM items WHERE id NOT IN (SELECT item FROM favorites);",
                )?;
            }
            Edit::Delete(id) => remove_history(&tx, id)?,
            Edit::Favorite(_) | Edit::Unfavorite(_) | Edit::Move { .. } => {
                save_favorites(&tx, &next)?;
                if let Edit::Unfavorite(id) = edit {
                    remove_orphan(&tx, id)?;
                }
            }
        }
        tx.commit()?;
        self.shelf = next;
        Ok(())
    }
}

fn insert_item(tx: &Transaction<'_>, entry: &Entry) -> Result<()> {
    let (width, height, bytes) = match &entry.content {
        Content::Text(text) => (0, 0, text.as_bytes()),
        Content::Image(image) => (image.width(), image.height(), image.as_raw().as_slice()),
    };
    tx.execute(
        "INSERT INTO items(id,width,height,data) VALUES(?1,?2,?3,?4)",
        params![i64::try_from(entry.id)?, width, height, bytes],
    )?;
    Ok(())
}

fn save_favorites(tx: &Transaction<'_>, shelf: &Shelf) -> Result<()> {
    tx.execute("DELETE FROM favorites", [])?;
    let mut insert = tx.prepare("INSERT INTO favorites(position,item) VALUES(?1,?2)")?;
    for (index, entry) in shelf.favorites.iter().enumerate() {
        insert.execute(params![i64::try_from(index)?, i64::try_from(entry.id)?])?;
    }
    Ok(())
}

fn remove_orphan(tx: &Transaction<'_>, id: u64) -> Result<()> {
    tx.execute(
        "DELETE FROM items WHERE id=?1
        AND NOT EXISTS(SELECT 1 FROM favorites WHERE item=?1)
        AND NOT EXISTS(SELECT 1 FROM history WHERE item=?1)",
        [i64::try_from(id)?],
    )?;
    Ok(())
}
fn remove_history(tx: &Transaction<'_>, id: u64) -> Result<()> {
    tx.execute("DELETE FROM history WHERE item=?1", [i64::try_from(id)?])?;
    remove_orphan(tx, id)
}

fn remove_pruned(tx: &Transaction<'_>, old: &Shelf, next: &Shelf) -> Result<()> {
    let keep: HashSet<_> = next.history().map(|e| e.id).collect();
    for entry in old.history().filter(|e| !keep.contains(&e.id)) {
        remove_history(tx, entry.id)?;
    }
    Ok(())
}

fn read_shelf(db: &Connection) -> Result<Shelf> {
    // Fetch in order without sorting the blobs. Favorite and history references
    // share a single Arc, even when both quotas are full.
    let mut shelf = Shelf::default();
    let mut read = db.prepare("SELECT width,height,data FROM items WHERE id=?1")?;
    let mut load = |id: u64, remaining: &mut usize| -> Result<Arc<Entry>> {
        let mut rows = read.query([i64::try_from(id)?])?;
        let row = rows.next()?.context("剪贴板条目缺失")?;
        let (w, h) = (row.get::<_, u32>(0)?, row.get::<_, u32>(1)?);
        let bytes = row.get_ref(2)?.as_blob()?;
        *remaining = remaining
            .checked_sub(bytes.len())
            .context("剪贴板数据超过容量限制")?;
        let content = if w == 0 && h == 0 {
            ensure!(bytes.len() <= TEXT_LIMIT, "剪贴板文字过长");
            Content::Text(std::str::from_utf8(bytes)?.to_owned())
        } else {
            ensure!(
                bytes.len().is_multiple_of(4)
                    && u64::from(w) * u64::from(h) == (bytes.len() / 4) as u64,
                "剪贴板图片尺寸异常"
            );
            Content::Image(RgbaImage::from_raw(w, h, bytes.to_vec()).context("剪贴板图片格式异常")?)
        };
        ensure!(content.valid(), "无效剪贴板内容");
        Ok(Arc::new(Entry::new(id, content)))
    };
    let mut remaining = BUDGET;
    let mut favorites = db.prepare("SELECT item FROM favorites ORDER BY position")?;
    for id in favorites.query_map([], |r| r.get::<_, i64>(0))? {
        ensure!(
            shelf.favorites.len() < FAVORITE_CAPACITY,
            "常用条目数量异常"
        );
        let id = u64::try_from(id?)?;
        shelf.next = shelf.next.max(id);
        shelf.favorites.push(load(id, &mut remaining)?);
    }
    remaining = BUDGET;
    let mut history = db.prepare("SELECT item,copied FROM history ORDER BY seq DESC")?;
    let mut rows = history.query([])?;
    while let Some(row) = rows.next()? {
        ensure!(shelf.history.len() < 100_000, "历史条目数量异常");
        let id = u64::try_from(row.get::<_, i64>(0)?)?;
        let copied = row.get_ref(1)?.as_str()?.parse::<DateTime<Utc>>()?;
        let entry = if let Some(entry) = shelf.favorites.iter().find(|e| e.id == id) {
            remaining = remaining
                .checked_sub(entry.content.bytes())
                .context("剪贴板历史过大")?;
            entry.clone()
        } else {
            load(id, &mut remaining)?
        };
        shelf.next = shelf.next.max(id);
        shelf.history.push((entry, copied));
    }
    Ok(shelf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip_history::HEADER;
    use chrono::Duration;

    fn text(value: &str) -> Content {
        Content::Text(value.to_owned())
    }
    fn image() -> Content {
        Content::Image(RgbaImage::from_pixel(
            125,
            20,
            image::Rgba([17, 30, 200, 23]),
        ))
    }
    fn ids(store: &Store) -> Vec<u64> {
        store.shelf.history().map(|e| e.id).collect()
    }
    fn count(db: &Connection) -> i64 {
        db.query_row("SELECT count(*) FROM items", [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn committed_snapshot_survives_process_exit_without_drop() -> Result<()> {
        const CHILD: &str = "DESKFACET_CLIP_TEST_PROCESS";
        let config = QuickClipConfig::default();
        let open = |dir: &Path| {
            Store::open(
                &dir.join("clipboard.sqlite3"),
                &dir.join("favorites.v1"),
                &config,
                Utc::now(),
            )
        };
        if let Some(dir) = std::env::var_os(CHILD) {
            let mut store = open(Path::new(&dir))?;
            store.record(text("跨进程恢复"), &config, Utc::now())?;
            store.record(image(), &config, Utc::now())?;
            store.edit(Edit::Favorite(1))?;
            // No cleanup hooks or connection destructor. Only durable commits survive.
            std::process::exit(0);
        }
        let dir = tempfile::tempdir()?;
        let result = std::process::Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "clip_history::store::tests::committed_snapshot_survives_process_exit_without_drop",
            ])
            .env(CHILD, dir.path())
            .output()?;
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let restored = open(dir.path())?;
        assert_eq!(ids(&restored), [2, 1]);
        assert!(restored.shelf.favorites[0].matches("跨进程恢复"));
        assert!(restored.shelf.history[0].0.content == image());
        #[cfg(target_os = "macos")]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(dir.path().join("clipboard.sqlite3"))?
                    .permissions()
                    .mode()
                    & 0o077,
                0
            );
        }
        Ok(())
    }

    #[test]
    fn restart_keeps_order_pixels_search_favorites_and_deletions() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("clipboard.sqlite3");
        let config = QuickClipConfig::default();
        let now = Utc::now();
        let open = || Store::open(&path, &dir.path().join("favorites.v1"), &config, now);
        let mut store = open()?;
        let sample = "  中文\nSQL ' ? \0 tEsT ";
        store.record(text(sample), &config, now)?;
        store.record(image(), &config, now)?;
        store.edit(Edit::Favorite(1))?;
        store.edit(Edit::Favorite(2))?;
        store.edit(Edit::Move { from: 2, to: 1 })?;
        store.record(text(sample), &config, now)?;
        assert_eq!(count(&store.db), 2);
        drop(store);
        let mut store = open()?;
        assert_eq!(ids(&store), [1, 2]);
        let shelf = store.shelf();
        assert!(shelf.history[0].0.content == text(sample));
        assert!(shelf.history[0].0.matches("test"));
        assert!(shelf.favorites[0].content == image());
        assert!(Arc::ptr_eq(&shelf.history[1].0, &shelf.favorites[0]));
        assert!(shelf.history[1].0.thumbnail.is_some());
        store.edit(Edit::Delete(2))?;
        drop(store);
        let mut store = open()?;
        assert_eq!(ids(&store), [1]);
        store.edit(Edit::Unfavorite(2))?;
        store.record(text("temporary"), &config, now)?;
        store.edit(Edit::Clear)?;
        drop(store);
        let mut store = open()?;
        assert!(ids(&store).is_empty());
        assert_eq!(count(&store.db), 1);
        assert!(store.shelf.favorites[0].content == text(sample));
        store.edit(Edit::Unfavorite(1))?;
        assert_eq!(count(&store.db), 0);
        Ok(())
    }

    #[test]
    fn recopy_top_refreshes_expiry_and_limits_survive_reopening() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("clips");
        let legacy = dir.path().join("favorites.v1");
        let mut config = QuickClipConfig {
            max_entries: 2,
            retention_months: 1,
            ..Default::default()
        };
        let now = "2024-01-31T12:00:00Z".parse::<DateTime<Utc>>()?;
        let mut store = Store::open(&path, &legacy, &config, now)?;
        for value in ["evicted", "old", "top"] {
            store.record(text(value), &config, now)?;
        }
        assert_eq!(count(&store.db), 2);
        store.edit(Edit::Favorite(2))?;
        assert!(!store.record(text("top"), &config, now + Duration::days(1))?);
        drop(store);
        let mut store = Store::open(&path, &legacy, &config, now + Duration::days(29))?;
        assert_eq!(ids(&store), [3]);
        assert_eq!(store.shelf.favorites[0].id, 2);
        store.record(image(), &config, now + Duration::days(29))?;
        config.max_entries = 1;
        assert!(store.prune(&config, now + Duration::days(29))?);
        drop(store);
        let store = Store::open(
            &path,
            &legacy,
            &QuickClipConfig::default(),
            now + Duration::days(29),
        )?;
        assert_eq!(ids(&store), [4]);
        assert_eq!(count(&store.db), 2);
        Ok(())
    }

    #[test]
    fn legacy_is_imported_once_and_invalid_input_can_be_repaired() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("clips");
        let legacy = dir.path().join("favorites.v1");
        let open = || Store::open(&path, &legacy, &QuickClipConfig::default(), Utc::now());
        fs::write(&legacy, b"invalid")?;
        assert!(open().is_err());
        assert_eq!(fs::read(&legacy)?, b"invalid");
        let mut bytes = HEADER.to_vec();
        for (w, h, raw) in [(0u32, 0u32, "常用".as_bytes()), (1, 1, &[1, 2, 3, 4][..])] {
            for n in [w, h, raw.len() as u32] {
                bytes.extend(n.to_le_bytes());
            }
            bytes.extend(raw);
        }
        fs::write(&legacy, &bytes)?;
        let mut store = open()?;
        assert!(ids(&store).is_empty());
        assert!(store.shelf.favorites[0].content == text("常用"));
        assert!(
            matches!(&store.shelf.favorites[1].content,Content::Image(img) if img.as_raw()==&[1,2,3,4])
        );
        store.edit(Edit::Unfavorite(1))?;
        drop(store);
        fs::write(&legacy, bytes)?;
        assert_eq!(open()?.shelf.favorites.len(), 1);
        Ok(())
    }

    #[test]
    fn failed_commits_keep_the_snapshot_and_database_unchanged() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("data");
        let config = QuickClipConfig::default();
        let open = || Store::open(&path, &dir.path().join("old"), &config, Utc::now());
        let mut store = open()?;
        store.record(text("keep"), &config, Utc::now())?;
        store.db.execute_batch(
            "CREATE TEMP TRIGGER reject BEFORE INSERT ON history
             BEGIN SELECT RAISE(ABORT, 'simulated failure'); END;",
        )?;
        assert!(store.record(image(), &config, Utc::now()).is_err());
        assert_eq!(count(&store.db), 1);
        store.db.execute_batch("PRAGMA query_only=ON")?;
        assert!(store.edit(Edit::Clear).is_err());
        assert!(store.edit(Edit::Favorite(1)).is_err());
        assert!(store.shelf.favorites.is_empty());
        assert_eq!(ids(&store), [1]);
        drop(store);
        assert_eq!(ids(&open()?), [1]);
        Ok(())
    }

    #[test]
    fn does_not_overwrite_corrupt_unknown_or_future_databases() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("data");
        let open = || {
            Store::open(
                &path,
                &dir.path().join("old"),
                &QuickClipConfig::default(),
                Utc::now(),
            )
        };
        fs::write(&path, b"broken file")?;
        assert!(open().is_err());
        assert_eq!(fs::read(&path)?, b"broken file");
        fs::remove_file(&path)?;
        Connection::open(&path)?.execute_batch("CREATE TABLE other(x INTEGER)")?;
        assert!(open().is_err());
        Connection::open(&path)?.execute_batch("PRAGMA user_version=99")?;
        let before = fs::read(&path)?;
        assert!(open().is_err());
        assert_eq!(before, fs::read(&path)?);
        Ok(())
    }
}
