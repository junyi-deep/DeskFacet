//! Exercise real GPUI buttons and key dispatch with a simulated native file dialog.
use super::{
    Arc, CaptureMode, CapturedDisplay, Event, ImagePoint, Rect, RgbaImage, Runtime, Stitcher,
    TaskToolbar, app, build,
};
use crate::{editor::ActiveCaptureEditor, overlay::Overlay, pin::PinView};
use gpui_kit::{AnyWindowHandle, App, Entity};
use gpui_kit::{TestAppContext, VisualTestContext};
use image::{AnimationDecoder, Frame, Rgba};
use snip_core::geometry::DisplayMap;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Case {
    Screenshot,
    Long,
    EditedLong,
    Gif,
}

fn setup(cx: &mut TestAppContext) -> (tempfile::TempDir, async_channel::Receiver<Event>) {
    let temp = tempfile::tempdir().unwrap();
    cx.update(gpui_kit::init);
    cx.update(app::bind_keys);
    let rx = cx.update(app::init_test_runtime);
    cx.update(|cx| {
        cx.global_mut::<Runtime>().config.save_directory = temp.path().to_path_buf();
        let (handle, view) =
            PinView::open(99, Arc::new(RgbaImage::new(32, 32)), false, cx).unwrap();
        cx.global_mut::<Runtime>()
            .pins
            .insert(99, app::PinRecord { handle, view });
    });
    (temp, rx)
}

fn display() -> CapturedDisplay {
    CapturedDisplay {
        id: 9401,
        image: Arc::new(RgbaImage::from_pixel(1280, 720, Rgba([50, 80, 120, 255]))),
        map: DisplayMap {
            desktop: Rect::new(0., 0., 1280., 720.),
            pixel_width: 1280,
            pixel_height: 720,
        },
        windows: vec![],
    }
}
fn drain(cx: &mut TestAppContext, rx: &async_channel::Receiver<Event>) {
    cx.run_until_parked();
    while let Ok(event) = rx.try_recv() {
        cx.update(|cx| app::handle(event, cx));
        cx.run_until_parked();
    }
}
fn screenshot(cx: &mut App) -> AnyWindowHandle {
    let d = display();
    let (h, overlay) = Overlay::open_prepared(
        d.clone(),
        app::texture(&d.image),
        CaptureMode::Screenshot,
        ImagePoint::new(100., 100.),
        true,
        cx,
    )
    .unwrap();
    cx.global_mut::<Runtime>().overlays.push(h);
    h.update(cx, |_, w, cx| {
        overlay.update(cx, |v, cx| {
            v.restore_selection(Rect::new(50., 80., 960., 240.), w, cx)
        })
    })
    .unwrap();
    h
}
fn task(gif: bool, cx: &mut App) -> (AnyWindowHandle, Entity<TaskToolbar>) {
    let (h, view) = build(display(), Rect::new(50., 80., 960., 240.), gif, cx).unwrap();
    view.update(cx, |v, cx| {
        if gif {
            let temp = Arc::new(tempfile::tempdir().unwrap());
            let path = temp.path().join("recording.gif");
            {
                let mut encoder =
                    image::codecs::gif::GifEncoder::new(std::fs::File::create(&path).unwrap());
                for color in [[255, 0, 0, 255], [0, 255, 0, 255]] {
                    encoder
                        .encode_frame(Frame::new(RgbaImage::from_pixel(16, 16, Rgba(color))))
                        .unwrap();
                }
            }
            v.path = Some(path);
            v.temporary = Some(temp);
        } else {
            let mut stitch = Stitcher::new(RgbaImage::new(960, 240), 16 * 1024 * 1024).unwrap();
            stitch.image = RgbaImage::from_pixel(960, 480, Rgba([55, 77, 101, 255]));
            stitch.frames = 2;
            v.stitch = Some(stitch);
            v.summary = Some((960, 480, 2));
        }
        cx.notify();
    });
    (h, view)
}
fn trigger(cx: &mut TestAppContext, h: AnyWindowHandle, key: &'static str) {
    let mut visual = VisualTestContext::from_window(h, cx);
    for _ in 0..2 {
        visual.update(|w, cx| {
            let _ = w.draw(cx);
        });
        cx.run_until_parked();
    }
    if key.ends_with("-save") {
        let b = visual.debug_bounds(key).expect("visible save button");
        visual.simulate_click(b.center(), Default::default());
    } else {
        cx.simulate_keystrokes(h, key);
    }
    cx.run_until_parked();
    assert!(cx.did_prompt_for_new_path(), "no dialog via {key}");
}
fn exercise(cx: &mut TestAppContext, case: Case) {
    let (temp, rx) = setup(cx);
    let blocked = temp.path().join("not-a-directory");
    std::fs::write(&blocked, b"keep").unwrap();
    let button = match case {
        Case::Gif | Case::Long => "task-save",
        _ => "annotation-save",
    };
    for key in [
        button,
        "ctrl-s",
        #[cfg(target_os = "macos")]
        "cmd-s",
    ] {
        let mut task_view = None;
        let (window, tools) = match case {
            Case::Screenshot => {
                let h = cx.update(screenshot);
                (h, h)
            }
            Case::EditedLong => {
                let (_, v) = cx.update(|cx| task(false, cx));
                cx.update(|cx| v.update(cx, |v, cx| v.export_long_capture(cx)));
                drain(cx, &rx);
                cx.update(|cx| {
                    let rt = cx.global::<Runtime>();
                    (
                        rt.pins[&(rt.next_pin - 1)].handle,
                        rt.annotation_toolbar.as_ref().unwrap().0,
                    )
                })
            }
            _ => {
                let (h, v) = cx.update(|cx| task(case == Case::Gif, cx));
                task_view = Some(v);
                (h, h)
            }
        };
        let target = if key == button { tools } else { window };
        if case == Case::Gif && key == button {
            cx.simulate_keystrokes(window, "4");
            cx.run_until_parked();
            cx.update(|cx| assert!(cx.global::<super::PreviewWindow>().0.is_some()));
        }
        let open = |cx: &mut App| {
            let rt = cx.global::<Runtime>();
            assert!(rt.pins.contains_key(&99), "unrelated pin closed");
            match case {
                Case::Screenshot => rt.overlays.contains(&window),
                Case::EditedLong => rt.pins.values().any(|p| p.handle == window),
                _ => rt.capture_task == Some(window),
            }
        };
        let ext = if case == Case::Gif {
            "gif"
        } else if key == "ctrl-s" {
            "jpg"
        } else {
            "png"
        };
        if case == Case::Gif && key == button {
            let existing = temp.path().join("taken.gif");
            std::fs::write(&existing, b"keep").unwrap();
            trigger(cx, target, key);
            cx.simulate_new_path_selection(|dir| Some(dir.join("taken")));
            drain(cx, &rx);
            assert!(cx.update(open));
            assert_eq!(std::fs::read(existing).unwrap(), b"keep");
        }
        let output = temp.path().join(format!("result-{key}.{ext}"));
        for path in [
            None,
            Some(temp.path().join("bad.txt")),
            Some(blocked.join(format!("bad.{ext}"))),
            Some(output.clone()),
        ] {
            trigger(cx, target, key);
            cx.simulate_keystrokes(target, "ctrl-s");
            assert!(cx.update(open));
            assert!(!output.exists());
            let success = path.as_ref() == Some(&output);
            cx.simulate_new_path_selection(|dir| {
                assert_eq!(dir, temp.path());
                path
            });
            drain(cx, &rx);
            assert!(!cx.did_prompt_for_new_path(), "duplicate dialog");
            assert_eq!(cx.update(open), !success, "{case:?} via {key}");
            if case == Case::Gif && key == button {
                cx.update(|cx| {
                    assert_eq!(cx.global::<super::PreviewWindow>().0.is_some(), !success)
                });
            }
            if !success && let Some(v) = &task_view {
                cx.update(|cx| {
                    let v = v.read(cx);
                    assert!(!v.locked());
                    if v.gif {
                        assert!(v.path.as_ref().unwrap().exists());
                    } else {
                        assert_eq!(v.stitch.as_ref().unwrap().frames, 2);
                    }
                });
            }
        }
        if case == Case::Gif {
            let gif = image::codecs::gif::GifDecoder::new(std::io::BufReader::new(
                std::fs::File::open(output).unwrap(),
            ))
            .unwrap();
            assert_eq!(gif.into_frames().collect_frames().unwrap().len(), 2);
        } else {
            let img = image::open(output).unwrap();
            assert_eq!(
                (img.width(), img.height()),
                (960, if case == Case::Screenshot { 240 } else { 480 })
            );
        }
    }
}
#[gpui_kit::test]
fn region_save(cx: &mut TestAppContext) {
    exercise(cx, Case::Screenshot)
}
#[gpui_kit::test]
fn long_save(cx: &mut TestAppContext) {
    exercise(cx, Case::Long)
}
#[gpui_kit::test]
fn edited_long_save(cx: &mut TestAppContext) {
    exercise(cx, Case::EditedLong)
}
#[gpui_kit::test]
fn gif_save(cx: &mut TestAppContext) {
    // Unlike the static images, preview frames wake GPUI from a real decoder
    // thread. Allow external I/O only in this test, before opening the preview.
    cx.executor().allow_parking();
    exercise(cx, Case::Gif)
}

#[gpui_kit::test]
fn stale_save_does_not_close_a_new_capture(cx: &mut TestAppContext) {
    let (dir, rx) = setup(cx);
    let h = cx.update(screenshot);
    let _old = cx.update(|cx| cx.global::<ActiveCaptureEditor>().0.upgrade().unwrap());
    trigger(cx, h, "ctrl-s");
    cx.update(app::close_overlays);
    let new = cx.update(screenshot);
    cx.simulate_new_path_selection(|_| Some(dir.path().join("old.png")));
    drain(cx, &rx);
    assert_eq!(
        cx.update(|cx| cx.global::<Runtime>().overlays.clone()),
        vec![new]
    );
}

#[gpui_kit::test]
fn jpeg_encoder_error_keeps_stitch_and_original_file(cx: &mut TestAppContext) {
    let (temp, rx) = setup(cx);
    let (h, v) = cx.update(|cx| task(false, cx));
    let dest = temp.path().join("unchanged.jpg");
    std::fs::write(&dest, b"previous contents").unwrap();
    // JPEG dimensions are limited to 16 bits. PNG can still export this image.
    cx.update(|cx| {
        v.update(cx, |v, _| {
            v.stitch.as_mut().unwrap().image = RgbaImage::new(65536, 1)
        })
    });
    trigger(cx, h, "ctrl-s");
    cx.simulate_new_path_selection(|_| Some(dest.clone()));
    drain(cx, &rx);
    cx.update(|cx| {
        assert_eq!(cx.global::<Runtime>().capture_task, Some(h));
        let v = v.read(cx);
        assert!(v.message.starts_with("保存失败"), "{}", v.message);
        assert_eq!(v.stitch.as_ref().unwrap().image.width(), 65536);
    });
    assert_eq!(std::fs::read(dest).unwrap(), b"previous contents");
    trigger(cx, h, "6");
    let png = temp.path().join("retry.png");
    cx.simulate_new_path_selection(|_| Some(png.clone()));
    drain(cx, &rx);
    assert_eq!(image::open(png).unwrap().width(), 65536);
    assert!(cx.update(|cx| cx.global::<Runtime>().capture_task.is_none()));
}

#[gpui_kit::test]
fn saving_long_result_leaves_another_capture_open(cx: &mut TestAppContext) {
    let (temp, rx) = setup(cx);
    cx.update(|cx| app::handle(Event::Edit(Arc::new(RgbaImage::new(960, 480))), cx));
    let owner = cx.update(|cx| cx.global::<Runtime>().pins[&1].handle);
    trigger(cx, owner, "ctrl-s");
    let overlay = cx.update(screenshot);
    cx.simulate_new_path_selection(|_| Some(temp.path().join("long.png")));
    drain(cx, &rx);
    cx.update(|cx| {
        let rt = cx.global::<Runtime>();
        assert!(rt.pins.contains_key(&99));
        assert!(!rt.pins.contains_key(&1));
        assert_eq!(rt.overlays, vec![overlay]);
    });
}
