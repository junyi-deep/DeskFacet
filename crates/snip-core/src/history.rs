use crate::config::{Config, atomic_write};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub path: PathBuf,
    pub created: String,
}
#[derive(Default, Serialize, Deserialize)]
pub struct History {
    pub entries: Vec<Entry>,
}
impl History {
    pub fn path() -> PathBuf {
        Config::path().with_file_name("history.toml")
    }
    pub fn load(path: &Path) -> std::io::Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(data) => toml::from_str(&data).map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::InvalidData, "历史索引格式无效")
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }
    /// Multiple editors can finish saving on separate worker threads. Atomic
    /// replacement alone does not serialize the read/modify/write sequence.
    pub fn record_saved(index: &Path, entry: Entry, limit: usize) -> Result<()> {
        static WRITER: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = WRITER.lock().unwrap_or_else(|e| e.into_inner());
        let mut history = Self::load(index)?;
        history.record(entry, limit);
        history.save(index)
    }
    pub fn record(&mut self, entry: Entry, limit: usize) {
        self.entries.retain(|e| e.path != entry.path);
        self.entries.insert(0, entry);
        self.entries.truncate(limit);
    }
    pub fn save(&self, path: &Path) -> Result<()> {
        atomic_write(path, toml::to_string_pretty(self)?.as_bytes())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn concurrent_saves_keep_both_directories_and_resaving_promotes_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let index = dir.path().join("history.toml");
        let entry = |name: &str| Entry {
            path: dir.path().join(name),
            created: "test".into(),
        };
        std::thread::scope(|s| {
            for name in ["one/shot.png", "two/shot.png", "one/movie.gif"] {
                let item = entry(name);
                let path = &index;
                s.spawn(move || History::record_saved(path, item, 10).unwrap());
            }
        });
        History::record_saved(&index, entry("one/movie.gif"), 10).unwrap();
        let history = History::load(&index).unwrap();
        assert_eq!(history.entries.len(), 3);
        assert_eq!(history.entries[0].path, dir.path().join("one/movie.gif"));
    }

    #[test]
    fn unreadable_history_is_never_replaced_by_a_new_entry() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.toml");
        let original = b"entries = [broken";
        std::fs::write(&path, original).unwrap();
        let entry = Entry {
            path: dir.path().join("export.png"),
            created: "test".into(),
        };
        assert!(History::record_saved(&path, entry, 100).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }

    #[test]
    fn retention_keeps_exported_files() {
        let dir = tempfile::tempdir().unwrap();
        let mut history = History::default();
        for i in 0..5 {
            let path = dir.path().join(format!("{i}.png"));
            std::fs::write(&path, b"fixture").unwrap();
            history.record(
                Entry {
                    path,
                    created: i.to_string(),
                },
                2,
            );
        }
        assert_eq!(history.entries.len(), 2);
        assert!(dir.path().join("0.png").exists());
        let path = dir.path().join("history.toml");
        history.save(&path).unwrap();
        assert_eq!(History::load(&path).unwrap().entries.len(), 2);
    }
}
