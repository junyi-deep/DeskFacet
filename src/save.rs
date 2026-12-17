//! A save belongs to its initiating editor or task, never to the focused window.
use crate::app::{self, Runtime};
use gpui_kit::{App, Keystroke, Task};
use snip_core::config::Config;
use std::path::{Path, PathBuf};

pub fn shortcut(key: &Keystroke) -> bool {
    key.key == "s"
        && !key.modifiers.shift
        && !key.modifiers.alt
        && (key.modifiers.control || (cfg!(target_os = "macos") && key.modifiers.platform))
}

#[derive(Clone, Copy)]
pub enum Kind {
    Image,
    Gif,
}

pub enum Outcome {
    Saved(PathBuf),
    Cancelled,
    Failed(anyhow::Error),
}
impl Outcome {
    pub fn completed(self, message: &mut String) -> bool {
        match self {
            Self::Saved(path) => {
                *message = format!("已保存 {}", path.display());
                true
            }
            Self::Cancelled => {
                *message = "已取消保存".into();
                false
            }
            Self::Failed(error) => {
                *message = format!("保存失败：{error}");
                false
            }
        }
    }
}

// Return ownership even on cancellation/error so a large stitch needn't be copied.
pub fn start<T: Send + 'static>(
    mut source: T,
    kind: Kind,
    cx: &App,
    write: impl FnOnce(&mut T, &Path) -> anyhow::Result<()> + Send + 'static,
) -> Task<(T, Outcome)> {
    let config = &cx.global::<Runtime>().config;
    let suffix = match kind {
        Kind::Gif => "gif",
        Kind::Image => &config.format,
    };
    let name = format!(
        "DeskFacet_{}.{suffix}",
        chrono::Local::now().format("%Y%m%d_%H%M%S")
    );
    let picker = cx.prompt_for_new_path(&config.save_directory, Some(&name));
    let history_limit = config.history_limit;
    let persist = !cfg!(test) && !crate::is_docs_demo();
    cx.spawn(async move |cx| {
        let mut path = match picker.await {
            Ok(Ok(Some(p))) => p,
            Ok(Ok(None)) => return (source, Outcome::Cancelled),
            _ => {
                return (
                    source,
                    Outcome::Failed(anyhow::anyhow!("无法打开保存对话框")),
                );
            }
        };
        if matches!(kind, Kind::Gif) && path.extension().is_none() {
            path.set_extension("gif");
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let invalid = match kind {
            Kind::Image if !matches!(ext.as_str(), "png" | "jpg" | "jpeg") => {
                Some("请选择 .png 或 .jpg 文件名")
            }
            Kind::Gif if ext != "gif" => Some("请选择 .gif 文件"),
            _ => None,
        };
        if let Some(reason) = invalid {
            return (source, Outcome::Failed(anyhow::anyhow!(reason)));
        }
        let (source, path, result) = cx
            .background_executor()
            .spawn(async move {
                let result = write(&mut source, &path);
                if result.is_ok() && persist && matches!(kind, Kind::Image) {
                    let history_path = snip_core::history::History::path();
                    let mut history = snip_core::history::History::load(&history_path);
                    history.record(
                        snip_core::history::Entry {
                            path: path.clone(),
                            created: chrono::Local::now().to_rfc3339(),
                        },
                        history_limit,
                    );
                    if let Err(e) = history.save(&history_path) {
                        tracing::warn!("历史索引保存失败: {e}");
                    }
                }
                (source, path, result)
            })
            .await;
        if let Err(error) = result {
            return (source, Outcome::Failed(error));
        }
        if let Some(parent) = path.parent() {
            cx.update(|cx| {
                let config = &mut cx.global_mut::<Runtime>().config;
                config.save_directory = parent.to_path_buf();
                if persist && let Err(error) = config.save(&Config::path()) {
                    app::status(cx, format!("保存位置记忆失败：{error}"));
                }
            });
        }
        (source, Outcome::Saved(path))
    })
}

pub fn write_image(image: &image::RgbaImage, path: &Path) -> anyhow::Result<()> {
    let mut data = std::io::Cursor::new(Vec::new());
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("jpeg"))
    {
        use image::buffer::ConvertBuffer;
        let rgb: image::RgbImage = image.convert();
        rgb.write_to(&mut data, image::ImageFormat::Jpeg)?;
    } else {
        image.write_to(&mut data, image::ImageFormat::Png)?;
    }
    snip_core::config::atomic_write(path, data.get_ref())
}
