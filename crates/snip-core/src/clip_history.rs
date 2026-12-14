//! Session history and explicitly saved favorites. Never persist the session list.
use crate::config::atomic_write;
use anyhow::{Context, Result, ensure};
use image::RgbaImage;
use std::{
    io::{Cursor, Read},
    path::Path,
    sync::Arc,
};

const CAPACITY: usize = 60;
const BUDGET: usize = 96 * 1024 * 1024;
const TEXT_LIMIT: usize = 1024 * 1024;
const HEADER: &[u8] = b"DFCLIP01";

#[derive(PartialEq)]
pub enum Content {
    Text(String),
    Image(RgbaImage),
}
impl Content {
    fn bytes(&self) -> usize {
        match self {
            Self::Text(text) => text.len(),
            Self::Image(image) => image.len(),
        }
    }
    fn valid(&self) -> bool {
        match self {
            Self::Text(text) => text.len() <= TEXT_LIMIT && !text.trim().is_empty(),
            Self::Image(image) => (1..=BUDGET).contains(&image.len()),
        }
    }
}

pub struct Entry {
    pub id: u64,
    pub content: Content,
    pub preview: String,
    pub thumbnail: Option<RgbaImage>,
    search: String,
}
impl Entry {
    fn new(id: u64, content: Content) -> Self {
        let (preview, thumbnail, search) = match &content {
            Content::Text(text) => (
                text.trim()
                    .chars()
                    .take(160)
                    .map(|c| if c.is_control() { ' ' } else { c })
                    .collect(),
                None,
                text.to_lowercase(),
            ),
            Content::Image(img) => {
                let label = format!("图片  {} × {}", img.width(), img.height());
                let scale = (96. / img.width() as f64)
                    .min(64. / img.height() as f64)
                    .min(1.);
                let thumb = image::imageops::resize(
                    img,
                    (img.width() as f64 * scale).round().max(1.) as u32,
                    (img.height() as f64 * scale).round().max(1.) as u32,
                    image::imageops::FilterType::Nearest,
                );
                (label.clone(), Some(thumb), format!("image {label}"))
            }
        };
        Self {
            id,
            content,
            preview,
            thumbnail,
            search,
        }
    }
    pub fn matches(&self, lower_query: &str) -> bool {
        self.search.contains(lower_query)
    }
}

#[derive(Default, Clone)]
pub struct Shelf {
    next: u64,
    pub history: Vec<Arc<Entry>>,
    pub favorites: Vec<Arc<Entry>>,
}
#[derive(Clone, Copy)]
pub enum Edit {
    Favorite(u64),
    Unfavorite(u64),
    Move { from: u64, to: u64 },
    Delete(u64),
    Clear,
}
impl Shelf {
    pub fn get(&self, id: u64) -> Option<&Arc<Entry>> {
        self.history
            .iter()
            .chain(&self.favorites)
            .find(|item| item.id == id)
    }
    pub fn record(&mut self, content: Content) -> bool {
        if !content.valid() {
            return false;
        }
        let existing = self
            .history
            .iter()
            .chain(&self.favorites)
            .find(|e| e.content == content)
            .cloned();
        let item = existing.unwrap_or_else(|| {
            self.next += 1;
            Arc::new(Entry::new(self.next, content))
        });
        if self
            .history
            .first()
            .is_some_and(|first| first.id == item.id)
        {
            return false;
        }
        self.history.retain(|e| e.id != item.id);
        self.history.insert(0, item);
        let mut remaining = BUDGET;
        self.history.truncate(CAPACITY);
        self.history.retain(|entry| {
            if let Some(n) = remaining.checked_sub(entry.content.bytes()) {
                remaining = n;
                true
            } else {
                false
            }
        });
        true
    }
    // Apply to a candidate first; a failed disk write must not change the visible order.
    pub fn edit(&mut self, edit: Edit, path: &Path) -> Result<()> {
        let mut next = self.favorites.clone();
        match edit {
            Edit::Delete(id) => {
                self.history.retain(|e| e.id != id);
                return Ok(());
            }
            Edit::Clear => {
                self.history.clear();
                return Ok(());
            }
            Edit::Favorite(id) => {
                if !next.iter().any(|item| item.id == id) {
                    next.push(self.get(id).context("条目已移除")?.clone());
                }
            }
            Edit::Unfavorite(id) => next.retain(|e| e.id != id),
            Edit::Move { from, to } => {
                let index = |id| next.iter().position(|e| e.id == id).context("条目已移除");
                let (a, b) = (index(from)?, index(to)?);
                let item = next.remove(a);
                next.insert(b, item);
            }
        }
        ensure!(
            next.len() <= CAPACITY
                && next.iter().map(|e| e.content.bytes()).sum::<usize>() <= BUDGET,
            "常用内容已满，请先移除部分条目"
        );
        // Fixed-size width/height/length followed by UTF-8 (0x0) or exact RGBA bytes.
        let mut bytes = HEADER.to_vec();
        for entry in &next {
            let (width, height, data) = match &entry.content {
                Content::Text(text) => (0, 0, text.as_bytes()),
                Content::Image(image) => (image.width(), image.height(), image.as_raw().as_slice()),
            };
            for n in [width, height, data.len() as u32] {
                bytes.extend(n.to_le_bytes());
            }
            bytes.extend_from_slice(data);
        }
        atomic_write(path, &bytes)?;
        self.favorites = next;
        Ok(())
    }
    pub fn load(path: &Path) -> Result<Self> {
        let file = match std::fs::File::open(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            f => f?,
        };
        let mut buf = Vec::new();
        let limit = BUDGET + CAPACITY * 12 + HEADER.len();
        file.take(limit as u64 + 1).read_to_end(&mut buf)?;
        ensure!(
            buf.len() <= limit && buf.starts_with(HEADER),
            "常用内容文件异常"
        );
        let mut reader = Cursor::new(&buf[HEADER.len()..]);
        let mut shelf = Self::default();
        let mut remaining = BUDGET;
        while reader.position() < reader.get_ref().len() as u64 {
            ensure!(shelf.favorites.len() < CAPACITY, "常用内容数量异常");
            let mut number = || -> Result<u32> {
                let mut n = [0; 4];
                reader.read_exact(&mut n)?;
                Ok(u32::from_le_bytes(n))
            };
            let (w, h, len) = (number()?, number()?, number()? as usize);
            remaining = remaining.checked_sub(len).context("常用内容过大")?;
            let mut bytes = vec![0; len];
            reader.read_exact(&mut bytes)?;
            let data = if w == 0 && h == 0 {
                Content::Text(String::from_utf8(bytes).ok().context("常用文字异常")?)
            } else {
                ensure!(
                    u64::from(w) * u64::from(h) == len as u64 / 4 && len.is_multiple_of(4),
                    "常用图片尺寸异常"
                );
                Content::Image(RgbaImage::from_raw(w, h, bytes).context("常用图片异常")?)
            };
            ensure!(data.valid(), "无效常用条目");
            shelf.next += 1;
            shelf.favorites.push(Arc::new(Entry::new(shelf.next, data)));
        }
        Ok(shelf)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search_repeat_and_clear_do_not_change_saved_order() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("favorites");
        let mut shelf = Shelf::default();
        let text = || Content::Text("  Test\n中文  ".into());
        assert!(shelf.record(text()));
        assert!(!shelf.record(text()));
        assert!(shelf.history[0].matches("test\n中"));
        shelf.edit(Edit::Favorite(1), &path).unwrap();
        let image = RgbaImage::from_pixel(400, 40, image::Rgba([1, 2, 3, 4]));
        shelf.record(Content::Image(image.clone()));
        assert_eq!(
            shelf.history[0].thumbnail.as_ref().unwrap().dimensions(),
            (96, 10)
        );
        shelf.edit(Edit::Favorite(2), &path).unwrap();
        shelf.edit(Edit::Move { from: 2, to: 1 }, &path).unwrap();
        shelf.record(text());
        assert_eq!(shelf.history[0].id, 1);
        assert_eq!(shelf.history.len(), 2);
        shelf.edit(Edit::Clear, &path).unwrap();
        assert!(shelf.history.is_empty());
        let mut loaded = Shelf::load(&path).unwrap();
        assert!(loaded.history.is_empty());
        assert!(loaded.favorites[0].content == Content::Image(image));
        assert!(loaded.favorites[1].content == text());
        loaded.edit(Edit::Unfavorite(1), &path).unwrap();
        assert_eq!(Shelf::load(&path).unwrap().favorites.len(), 1);
    }
    #[test]
    fn invalid_data_is_bounded_and_failed_writes_are_transactional() {
        let dir = tempfile::tempdir().unwrap();
        let mut shelf = Shelf::default();
        assert!(!shelf.record(Content::Text(" ".repeat(TEXT_LIMIT + 1))));
        for i in 0..CAPACITY + 2 {
            shelf.record(Content::Text(i.to_string()));
        }
        assert_eq!(shelf.history.len(), CAPACITY);
        assert!(shelf.get(2).is_none());
        assert!(shelf.edit(Edit::Favorite(3), dir.path()).is_err());
        assert!(shelf.favorites.is_empty());
        let path = dir.path().join("damaged");
        std::fs::write(&path, [HEADER, &[255u8; 12]].concat()).unwrap();
        assert!(Shelf::load(&path).is_err());
    }
}
