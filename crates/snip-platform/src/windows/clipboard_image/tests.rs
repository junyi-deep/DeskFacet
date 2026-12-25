use super::{GetOpenClipboardWindow, Owner};
use crate::{ClipboardProvider, NativeClipboard};
use clipboard_win::{Clipboard, formats::CF_DIBV5, raw, register_format};
use image::{ImageFormat, Rgba, RgbaImage};
use std::{
    borrow::Cow,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

fn read_format(format: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    raw::get_vec(format, &mut bytes).expect("read clipboard format while holding it open");
    bytes
}

fn decode_png(bytes: &[u8]) -> RgbaImage {
    image::load_from_memory_with_format(bytes, ImageFormat::Png)
        .expect("decodable clipboard PNG")
        .into_rgba8()
}

fn check_dibv5(data: &[u8], image: &RgbaImage) {
    // GlobalSize may include extra allocator padding after the bitmap.
    const HEADER: usize = 124;
    assert!(data.len() >= HEADER + image.as_raw().len());
    let field = |offset: usize| u32::from_le_bytes(data[offset..offset + 4].try_into().unwrap());
    assert_eq!(field(0), HEADER as u32);
    assert_eq!(field(4), image.width());
    assert_eq!(
        field(8),
        image.height(),
        "positive height for bottom-up DIB"
    );
    assert_eq!(u16::from_le_bytes([data[12], data[13]]), 1);
    assert_eq!(u16::from_le_bytes([data[14], data[15]]), 32);
    assert_eq!(field(16), 3, "BI_BITFIELDS");
    assert_eq!(field(20) as usize, image.as_raw().len());
    assert_eq!(
        [field(40), field(44), field(48), field(52)],
        [0x00ff0000, 0x0000ff00, 0x000000ff, 0xff000000]
    );
    for (x, y, pixel) in image.enumerate_pixels() {
        let offset = HEADER + 4 * ((image.height() - 1 - y) * image.width() + x) as usize;
        let [r, g, b, a] = pixel.0;
        assert_eq!(&data[offset..offset + 4], &[b, g, r, a], "pixel ({x},{y})");
    }
}

#[test]
#[ignore = "Replaces the Windows system clipboard. Run only on an isolated CI runner."]
fn image_write_recovers_from_windows_clipboard_contention() {
    let png = register_format("PNG").expect("register PNG").get();
    let before = RgbaImage::from_pixel(2, 1, Rgba([7, 13, 31, 255]));
    let image = RgbaImage::from_fn(3, 2, |x, y| {
        Rgba([20 + x as u8, 60 + y as u8, 120, 255 - 50 * x as u8])
    });
    NativeClipboard
        .write_image(&before)
        .expect("seed clipboard");

    let cancelled = snip_core::ocr::Cancellation::default();
    cancelled.cancel();
    assert!(
        NativeClipboard
            .write_image_cancellable(&image, &cancelled)
            .is_err()
    );
    assert!(NativeClipboard.write_image(&RgbaImage::new(0, 0)).is_err());

    // Channels establish the contention, not a guess about thread scheduling.
    // The watchdog also releases the clipboard if the writer never times out.
    let watchdog = Duration::from_secs(10);
    thread::scope(|scope| {
        let (ready, held) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let holder = scope.spawn(move || {
            // Both the legacy writer and Clipboard::new use a null HWND.
            // Two null handles don't establish contention between distinct
            // windows. Verify an actual competing HWND before starting either writer.
            let window = Owner::new().expect("create independent clipboard holder");
            let _guard = Clipboard::new_attempts_for(window.0.0, 200)
                .expect("acquire clipboard on other thread");
            assert_eq!(unsafe { GetOpenClipboardWindow() }.unwrap(), window.0);
            ready.send(()).unwrap();
            gate.recv_timeout(watchdog)
                .expect("writer must give up under persistent contention");
            let original = read_format(png);
            thread::sleep(Duration::from_millis(120));
            original
        });
        held.recv_timeout(watchdog).expect("clipboard holder ready");
        let started = Instant::now();
        let legacy = arboard::Clipboard::new()
            .unwrap()
            .set_image(arboard::ImageData {
                width: image.width() as usize,
                height: image.height() as usize,
                bytes: Cow::Borrowed(image.as_raw()),
            });
        assert!(
            matches!(legacy, Err(arboard::Error::ClipboardOccupied)),
            "legacy write under contention: {legacy:?}"
        );
        let legacy_time = started.elapsed();
        let started = Instant::now();
        let busy = NativeClipboard
            .write_image(&image)
            .expect_err("cannot replace a locked clipboard");
        assert!(busy.to_string().contains("正忙"), "{busy}");
        let timeout = started.elapsed();
        assert!(
            timeout >= Duration::from_millis(600) && timeout < watchdog,
            "{timeout:?}"
        );
        release.send(()).unwrap();
        let started = Instant::now();
        NativeClipboard
            .write_image(&image)
            .expect("recover when the other thread releases");
        eprintln!(
            "arboard busy: {legacy_time:?}, writer timeout: {timeout:?}, recovered in {:?}",
            started.elapsed()
        );
        assert_eq!(decode_png(&holder.join().unwrap()), before);
    });

    let (png_bytes, dib) = {
        let _guard = Clipboard::new_attempts(200).expect("reopen after write");
        (read_format(png), read_format(CF_DIBV5))
    };
    assert_eq!(decode_png(&png_bytes), image);
    check_dibv5(&dib, &image);
}
