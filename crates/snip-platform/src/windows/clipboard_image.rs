//! Immediate image publication. All conversion and allocation happen on the
//! calling worker, before taking the shared Windows clipboard lock.
use anyhow::{Context, Result, bail, ensure};
use image::{ImageEncoder, RgbaImage, codecs::png::PngEncoder};
use snip_core::ocr::Cancellation;
use std::time::{Duration, Instant};
use windows::{
    Win32::{
        Foundation::{
            ERROR_ACCESS_DENIED, ERROR_BUSY, ERROR_LOCK_VIOLATION, GlobalFree, HANDLE, HGLOBAL,
            HWND,
        },
        Graphics::Gdi::{BI_BITFIELDS, BITMAPV5HEADER, LCS_GM_IMAGES},
        System::{
            DataExchange::{
                EmptyClipboard, GetClipboardSequenceNumber, GetOpenClipboardWindow,
                SetClipboardData,
            },
            Memory::{GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalUnlock},
            Ole::CF_DIBV5,
        },
        UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE},
    },
    core::w,
};

// EmptyClipboard must associate the data with a non-null owner. This window
// is message-only, never activated and destroyed on the same thread. We never
// use delayed rendering, so it need not survive the transfer.
struct Owner(HWND);
impl Owner {
    fn new() -> Result<Self> {
        let window = unsafe {
            CreateWindowExW(
                Default::default(),
                w!("STATIC"),
                w!(""),
                Default::default(),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
        }
        .context("无法创建剪贴板窗口")?;
        Ok(Self(window))
    }
    fn open(&self, cancel: &Cancellation) -> Result<clipboard_win::Clipboard> {
        let start = Instant::now();
        let mut delay = 5;
        let mut attempts = 0;
        loop {
            ensure!(!cancel.cancelled(), "已取消复制");
            attempts += 1;
            let code = match clipboard_win::Clipboard::new_for(self.0.0) {
                Ok(guard) => return Ok(guard),
                Err(error) => error.raw_code() as u32,
            };
            let busy = [ERROR_ACCESS_DENIED, ERROR_BUSY, ERROR_LOCK_VIOLATION]
                .iter()
                .any(|e| e.0 == code)
                // A competing window is positive evidence of contention, even
                // when the caller did not receive a useful last error.
                || unsafe { GetOpenClipboardWindow() }.is_ok_and(|hwnd| hwnd != self.0);
            let remaining = Duration::from_millis(650).saturating_sub(start.elapsed());
            if !busy || remaining.is_zero() {
                tracing::warn!(
                    code,
                    attempts,
                    elapsed_ms = start.elapsed().as_millis() as u64,
                    "OpenClipboard failed"
                );
                if busy {
                    bail!("剪贴板正忙，请稍后重试");
                }
                bail!("无法打开剪贴板（Windows 错误 {code}）");
            }
            std::thread::sleep(remaining.min(Duration::from_millis(delay)));
            delay = (delay * 2).min(80);
        }
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

// SetClipboardData takes ownership on success only. A timeout, cancellation,
// or failed publication frees any data still owned by this worker.
struct Block(HGLOBAL);
impl Drop for Block {
    fn drop(&mut self) {
        unsafe {
            let _ = GlobalFree(Some(self.0));
        }
    }
}
impl Block {
    fn build(size: usize, fill: impl FnOnce(&mut [u8])) -> Result<Self> {
        let block = Self(
            unsafe { GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, size) }
                .context("剪贴板图片内存不足")?,
        );
        let ptr = unsafe { GlobalLock(block.0) }.cast::<u8>();
        ensure!(!ptr.is_null(), "无法访问剪贴板图片缓冲区");
        // The zeroed allocation is exclusively ours until it is unlocked.
        fill(unsafe { std::slice::from_raw_parts_mut(ptr, size) });
        unsafe {
            let _ = GlobalUnlock(block.0);
        }
        Ok(block)
    }
    fn publish(self, format: u32) -> windows::core::Result<()> {
        unsafe {
            SetClipboardData(format, Some(HANDLE(self.0.0)))?;
        }
        std::mem::forget(self);
        Ok(())
    }
}

fn dib(image: &RgbaImage) -> Result<Block> {
    let (width, height) = image.dimensions();
    let bytes = u32::try_from(image.as_raw().len()).context("图片超出 Windows 位图大小限制")?;
    let header = BITMAPV5HEADER {
        bV5Size: size_of::<BITMAPV5HEADER>() as u32,
        bV5Width: width.try_into()?,
        bV5Height: height.try_into()?,
        bV5Planes: 1,
        bV5BitCount: 32,
        bV5Compression: BI_BITFIELDS,
        bV5SizeImage: bytes,
        bV5RedMask: 0x00ff0000,
        bV5GreenMask: 0x0000ff00,
        bV5BlueMask: 0x000000ff,
        bV5AlphaMask: 0xff000000,
        bV5CSType: 0x73524742, // LCS_sRGB
        bV5Intent: LCS_GM_IMAGES as u32,
        ..Default::default()
    };
    let offset = size_of::<BITMAPV5HEADER>();
    Block::build(offset + bytes as usize, |out| {
        // Positive height for readers requiring bottom-up 32-bit BGRA.
        unsafe {
            out.as_mut_ptr()
                .cast::<BITMAPV5HEADER>()
                .write_unaligned(header);
        }
        let stride = width as usize * 4;
        for (dst, src) in out[offset..]
            .chunks_exact_mut(stride)
            .zip(image.as_raw().chunks_exact(stride).rev())
        {
            for (bgra, rgba) in dst
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(src.as_chunks::<4>().0)
            {
                bgra.copy_from_slice(&[rgba[2], rgba[1], rgba[0], rgba[3]]);
            }
        }
    })
}

pub(super) fn write(image: &RgbaImage, cancel: &Cancellation) -> Result<()> {
    ensure!(image.width() > 0 && image.height() > 0, "图片为空");
    // ImageBuffer::from_raw also accepts buffers larger than the image.
    ensure!(
        u64::from(image.width()) * u64::from(image.height()) == (image.as_raw().len() / 4) as u64
            && image.as_raw().len().is_multiple_of(4),
        "图片像素长度不匹配"
    );
    let sequence = unsafe { GetClipboardSequenceNumber() };
    let format = clipboard_win::register_format("PNG").context("无法注册剪贴板 PNG 格式")?;
    let png = {
        let mut data = Vec::new();
        PngEncoder::new(&mut data)
            .write_image(
                image.as_raw(),
                image.width(),
                image.height(),
                image::ExtendedColorType::Rgba8,
            )
            .context("无法编码剪贴板 PNG")?;
        Block::build(data.len(), |bytes| bytes.copy_from_slice(&data))?
    };
    ensure!(!cancel.cancelled(), "已取消复制");
    let bitmap = dib(image)?;
    let owner = Owner::new()?;
    let clipboard = owner.open(cancel)?;
    ensure!(!cancel.cancelled(), "已取消复制");
    ensure!(
        unsafe { GetClipboardSequenceNumber() } == sequence,
        "剪贴板内容已改变，请重新复制"
    );
    unsafe { EmptyClipboard() }.context("无法清空剪贴板")?;
    // A partial transfer is still a usable image. Never clear it to retry.
    let png_result = png.publish(format.get());
    let dib_result = bitmap.publish(CF_DIBV5.0.into());
    drop(clipboard);
    match (png_result, dib_result) {
        (Err(png), Err(dib)) => {
            tracing::warn!(%png, %dib, "SetClipboardData failed");
            bail!("Windows 无法写入剪贴板图片，请重试");
        }
        (Err(e), _) => tracing::warn!(%e, "PNG unavailable; copied DIBV5"),
        (_, Err(e)) => tracing::warn!(%e, "DIBV5 unavailable; copied PNG"),
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
#[path = "clipboard_image/tests.rs"]
mod tests;
