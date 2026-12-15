//! Publish encoded animation, never a decoded first frame.
use anyhow::{Context, Result, ensure};
use raw_window_handle::RawWindowHandle;
use std::path::Path;

pub struct GifClipboard {
    #[cfg(target_os = "windows")]
    owner: isize,
}

impl GifClipboard {
    pub fn new(_window: RawWindowHandle) -> Result<Self> {
        #[cfg(target_os = "windows")]
        let RawWindowHandle::Win32(window) = _window else {
            anyhow::bail!("无法获取剪贴板窗口");
        };
        Ok(Self {
            #[cfg(target_os = "windows")]
            owner: window.hwnd.get(),
        })
    }

    pub fn write(self, path: &Path) -> Result<()> {
        let data = std::fs::read(path).context("无法读取录制文件")?;
        ensure!(
            (data.starts_with(b"GIF89a") || data.starts_with(b"GIF87a"))
                && data.last() == Some(&0x3b),
            "GIF 文件不完整"
        );
        #[cfg(target_os = "macos")]
        {
            objc2::rc::autoreleasepool(|_| {
                publish(&objc2_app_kit::NSPasteboard::generalPasteboard(), data)
            })
        }
        #[cfg(target_os = "windows")]
        {
            use clipboard_win::{Clipboard, raw, register_format};
            let gif = register_format("GIF").context("无法注册 GIF 格式")?;
            let mime = register_format("image/gif").context("无法注册 image/gif 格式")?;
            let _clipboard = Clipboard::new_attempts_for(self.owner as _, 10)
                .map_err(|_| anyhow::anyhow!("剪贴板正忙，请重试"))?;
            raw::set(gif.get(), &data).map_err(|e| anyhow::anyhow!("无法写入 GIF：{e}"))?;
            // Also support applications that accept only MIME data or dropped files.
            if raw::set_without_clear(mime.get(), &data).is_err() {
                tracing::warn!("无法添加 image/gif 剪贴板格式");
            }
            if let Some(file) = path.to_str()
                && raw::set_file_list(&[file]).is_err()
            {
                tracing::warn!("无法添加 GIF 文件列表格式");
            }
            Ok(())
        }
    }
}

#[cfg(target_os = "macos")]
fn publish(board: &objc2_app_kit::NSPasteboard, data: Vec<u8>) -> Result<()> {
    use objc2_foundation::{NSData, ns_string};
    let data = NSData::from_vec(data);
    board.clearContents();
    ensure!(
        board.setData_forType(Some(&data), ns_string!("com.compuserve.gif")),
        "无法将 GIF 写入剪贴板"
    );
    Ok(())
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn private_pasteboard_preserves_both_frames() {
    use image::{
        AnimationDecoder, Frame, Rgba, RgbaImage,
        codecs::gif::{GifDecoder, GifEncoder},
    };
    use objc2_foundation::ns_string;
    let mut bytes = Vec::new();
    {
        let mut encoder = GifEncoder::new(&mut bytes);
        for red in [0, 255] {
            encoder
                .encode_frame(Frame::new(RgbaImage::from_pixel(
                    4,
                    4,
                    Rgba([red, 0, 0, 255]),
                )))
                .unwrap();
        }
    }
    objc2::rc::autoreleasepool(|_| {
        let board = objc2_app_kit::NSPasteboard::pasteboardWithUniqueName();
        publish(&board, bytes.clone()).unwrap();
        let read = board
            .dataForType(ns_string!("com.compuserve.gif"))
            .unwrap()
            .to_vec();
        board.clearContents();
        assert_eq!(read, bytes);
        let frames = GifDecoder::new(std::io::Cursor::new(read))
            .unwrap()
            .into_frames()
            .collect_frames()
            .unwrap();
        assert_eq!(frames.len(), 2);
        assert_ne!(frames[0].buffer(), frames[1].buffer());
    });
}
