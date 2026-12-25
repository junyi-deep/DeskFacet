//! A save belongs to its initiating editor or task, never to the focused window.
use crate::app::{self, Runtime};
use gpui_kit::{App, Keystroke, Task};
use snip_core::config::Config;
use std::path::{Path, PathBuf};

/// Notify a visible history page only after the file and its index are ready.
pub(crate) struct Saved;
impl gpui_kit::Global for Saved {}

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
    write: impl FnOnce(&mut T, &Path, bool) -> anyhow::Result<()> + Send + 'static,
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
    let original_directory = config.save_directory.clone();
    let picker = cx.prompt_for_new_path(&original_directory, Some(&name));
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
        // The native picker can confirm replacement only for its exact path.
        let inferred_suffix = matches!(kind, Kind::Gif) && path.extension().is_none();
        if inferred_suffix {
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
        let (source, path, result, index_failed) = cx
            .background_executor()
            .spawn(async move {
                let result = write(&mut source, &path, !inferred_suffix);
                let mut index_failed = false;
                if result.is_ok() && persist {
                    let history_path = snip_core::history::History::path();
                    if let Err(e) = snip_core::history::History::record_saved(
                        &history_path,
                        snip_core::history::Entry {
                            path: path.clone(),
                            created: chrono::Local::now().to_rfc3339(),
                        },
                        history_limit,
                    ) {
                        tracing::warn!("历史索引保存失败: {e}");
                        index_failed = true;
                    }
                }
                (source, path, result, index_failed)
            })
            .await;
        if let Err(error) = result {
            return (source, Outcome::Failed(error));
        }
        if let Some(parent) = path.parent() {
            cx.update(|cx| {
                let config = &mut cx.global_mut::<Runtime>().config;
                if remember_directory(config, &original_directory, parent)
                    && persist
                    && let Err(error) = config.save(&Config::path())
                {
                    app::status(cx, format!("保存位置记忆失败：{error}"));
                }
                if index_failed {
                    app::status(
                        cx,
                        "文件已保存，但无法更新历史索引。请检查索引格式和写入权限。",
                    );
                }
                cx.set_global(Saved);
            });
        }
        (source, Outcome::Saved(path))
    })
}

// A slow export must not undo a newer change in Settings.
fn remember_directory(config: &mut Config, original: &Path, parent: &Path) -> bool {
    if config.save_directory != original || original == parent {
        return false;
    }
    config.save_directory = parent.to_path_buf();
    true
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn late_save_does_not_revert_an_explicit_directory_change() {
        let mut config = Config::default();
        let initial = config.save_directory.clone();
        assert!(remember_directory(
            &mut config,
            &initial,
            Path::new("chosen")
        ));
        assert!(!remember_directory(
            &mut config,
            &initial,
            Path::new("late")
        ));
        assert_eq!(config.save_directory, Path::new("chosen"));
    }
}
