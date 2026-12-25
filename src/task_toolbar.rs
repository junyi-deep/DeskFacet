//! Live capture controls attached to the selected desktop region.
use crate::app::{self, Event, Runtime};
use crate::overlay::CaptureMode;
use crate::ui::{glyph, tipped};
use gpui_kit::{
    component::{
        button::*,
        input::{Input, InputEvent, InputState},
        *,
    },
    prelude::*,
    *,
};
use image::RgbaImage;
use snip_core::{
    geometry::{Point as ImagePoint, Rect, place_toolbar},
    ocr::Cancellation,
    recording::{RecordingControl, record_gif},
    stitch::{StitchError, Stitcher},
};
use snip_platform::{CapturedDisplay, NativeClipboard};
use std::{
    path::PathBuf,
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

pub(crate) fn action_icon(name: &'static str, key: &'static str) -> Div {
    div()
        .relative()
        .size(px(24.))
        .child(
            div()
                .absolute()
                .top(px(3.))
                .left(px(3.))
                .child(glyph(name, 15.)),
        )
        .child(
            div()
                .absolute()
                .right_0()
                .bottom_0()
                .text_size(px(9.))
                .line_height(px(9.))
                .child(key),
        )
}

pub fn start(
    display: CapturedDisplay,
    rect: Rect,
    gif: bool,
    rate: u32,
    cx: &mut App,
) -> anyhow::Result<()> {
    let (handle, view) = build(display, rect, gif, cx)?;
    handle.update(cx, |_, w, cx| {
        view.update(cx, |v, cx| {
            v.rate = rate;
            v.sync_rate(w, cx);
            if v.capture_allowed {
                if gif {
                    v.start_recording(cx);
                } else {
                    v.monitor(false, cx);
                }
            }
        })
    })?;
    Ok(())
}

pub fn open(
    display: CapturedDisplay,
    rect: Rect,
    gif: bool,
    cx: &mut App,
) -> anyhow::Result<AnyWindowHandle> {
    build(display, rect, gif, cx).map(|(handle, _)| handle)
}
fn build(
    mut display: CapturedDisplay,
    rect: Rect,
    gif: bool,
    cx: &mut App,
) -> anyhow::Result<(AnyWindowHandle, Entity<TaskToolbar>)> {
    let (bounds, display_id) = app::display_bounds(&display, cx);
    let screen = Rect::new(
        f32::from(bounds.origin.x),
        f32::from(bounds.origin.y),
        f32::from(bounds.size.width),
        f32::from(bounds.size.height),
    );
    let selected = Rect::new(
        screen.x + rect.x / display.map.pixel_width as f32 * screen.width,
        screen.y + rect.y / display.map.pixel_height as f32 * screen.height,
        rect.width / display.map.pixel_width as f32 * screen.width,
        rect.height / display.map.pixel_height as f32 * screen.height,
    );
    let toolbar = toolbar_placement(selected, screen, gif);
    // A live session needs display metadata, not the original frozen desktop.
    display.image = Arc::new(RgbaImage::new(0, 0));
    let (handle, view) = crate::window_pool::open(
        crate::window_pool::Role::Task,
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(toolbar.x), px(toolbar.y)),
                size(px(toolbar.width), px(toolbar.height)),
            ))),
            titlebar: None,
            kind: WindowKind::PopUp,
            focus: true,
            is_resizable: false,
            is_movable: false,
            is_minimizable: false,
            window_background: WindowBackgroundAppearance::Transparent,
            display_id,
            ..Default::default()
        },
        cx,
        |w, cx| {
            w.set_window_title(if gif {
                "DeskFacet · GIF 控制栏"
            } else {
                "DeskFacet · 长截图控制栏"
            });
            app::apply_style(w, snip_platform::WindowStyle::default());
            w.on_window_should_close(cx, |w, cx| {
                app::send(cx, Event::CloseTask(w.window_handle()));
                false
            });
            cx.new(|cx| {
                let focus = cx.focus_handle();
                focus.focus(w, cx);
                let rate = if gif {
                    cx.global::<Runtime>().config.gif.fps
                } else {
                    450
                };
                let rate_input =
                    cx.new(|cx| InputState::new(w, cx).default_value(rate.to_string()));
                let rate_subscription =
                    cx.subscribe(&rate_input, |v: &mut TaskToolbar, _, _: &InputEvent, cx| {
                        if let Ok(rate) = v.rate_input.read(cx).value().parse::<u32>() {
                            let rate = rate
                                .clamp(if v.gif { 1 } else { 100 }, if v.gif { 30 } else { 5000 });
                            if rate != v.rate && !v.recording {
                                v.rate = rate;
                                cx.notify();
                            }
                        }
                    });
                TaskToolbar {
                    rate_input,
                    _rate_subscription: rate_subscription,
                    focus,
                    rate,
                    pixels_per_point: display.map.pixel_width as f32 / screen.width,
                    display,
                    rect,
                    gif,
                    handle: w.window_handle(),
                    control: Default::default(),
                    recording: false,
                    copying: false,
                    saving: false,
                    message: if gif {
                        "调整帧率后，点击播放键开始录制"
                    } else {
                        "点击开始后，在选区内缓慢滚动"
                    }
                    .into(),
                    path: None,
                    temporary: None,
                    preview: None,
                    stitch: None,
                    summary: None,
                    pending: None,
                    busy: false,
                    auto: false,
                    watch: false,
                    generation: 0,
                    empty_frames: 0,
                    cancel: Default::default(),
                    excluded: 0,
                    capture_allowed: true,
                }
            })
        },
    )?;
    if let Err(error) = open_region_frame(selected, display_id, cx) {
        let _ = handle.update(cx, |_, w, cx| {
            crate::window_pool::park(crate::window_pool::Role::Task, w, cx)
        });
        return Err(error);
    }
    cx.global_mut::<Runtime>().capture_task = Some(handle);
    let exclusion = handle.update(cx, |_, w, _| {
        if crate::is_docs_demo() {
            Ok(0)
        } else {
            app::raw(w).and_then(snip_platform::exclude_capture_controls)
        }
    })?;
    view.update(cx, |v, cx| {
        match exclusion {
            Ok(id) => v.excluded = id,
            Err(e)
                if toolbar.intersect(selected).width > 0.
                    && toolbar.intersect(selected).height > 0. =>
            {
                v.capture_allowed = false;
                v.message = format!("无法排除控制栏：{e}。请缩小区域，在下方留出控制栏空间。");
            }
            Err(e) => {
                tracing::warn!("capture toolbar exclusion unavailable outside selection: {e}")
            }
        }
        #[cfg(debug_assertions)]
        if gif && crate::is_docs_demo() && std::env::args().any(|a| a == "gif-ready") {
            v.path = Some(PathBuf::from(
                "docs/ui-screenshots/v0.1.5-click-effects.gif",
            ));
            v.message = "录制完成，可预览、复制或保存".into();
        }
        cx.notify();
    });
    Ok((handle, view))
}

fn capture_frame(
    display: u32,
    rect: Rect,
    excluded: u32,
    show_cursor: bool,
) -> anyhow::Result<RgbaImage> {
    #[cfg(debug_assertions)]
    if crate::is_docs_demo() {
        return Ok(crate::docs_demo::capture(rect));
    }
    snip_platform::capture_region_excluding(display, rect, excluded, show_cursor)
}

fn toolbar_placement(selected: Rect, screen: Rect, gif: bool) -> Rect {
    let width = if gif { 454. } else { 544. };
    place_toolbar(
        selected,
        screen,
        width,
        if screen.width < width + 16. {
            192.
        } else if gif {
            96.
        } else {
            108.
        },
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LongFinish {
    Edit,
    Copy,
    Save,
}

struct TaskToolbar {
    pixels_per_point: f32,
    display: CapturedDisplay,
    rect: Rect,
    gif: bool,
    handle: AnyWindowHandle,
    control: RecordingControl,
    focus: FocusHandle,
    rate: u32,
    rate_input: Entity<InputState>,
    _rate_subscription: Subscription,
    recording: bool,
    copying: bool,
    saving: bool,
    message: String,
    path: Option<PathBuf>,
    temporary: Option<Arc<tempfile::TempDir>>,
    preview: Option<AnyWindowHandle>,
    stitch: Option<Stitcher>,
    summary: Option<(u32, u32, usize)>,
    pending: Option<LongFinish>,
    busy: bool,
    auto: bool,
    watch: bool,
    generation: u64,
    empty_frames: u32,
    cancel: Cancellation,
    excluded: u32,
    capture_allowed: bool,
}
impl Drop for TaskToolbar {
    fn drop(&mut self) {
        self.control.cancel();
        self.cancel.cancel();
    }
}
fn restore_trails(cx: &mut App) {
    let idle = !cx.global::<Runtime>().capture_busy
        && cx.global::<Runtime>().overlays.is_empty()
        && cx.global::<Runtime>().capture_task.is_none()
        && !cx
            .global::<Runtime>()
            .recordings
            .iter()
            .any(|c| !c.done.load(Ordering::Relaxed));
    if idle {
        app::set_trails_visible(cx, true);
    }
}
impl TaskToolbar {
    fn action(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.cancel.cancelled() || (self.saving && key != "escape") {
            return false;
        }
        match key {
            "escape" => self.close(cx),
            "l" => self.switch_mode(CaptureMode::Long, w, cx),
            "g" => self.switch_mode(CaptureMode::Gif, w, cx),
            "s" => self.switch_mode(CaptureMode::Screenshot, w, cx),
            "1" if self.gif => self.start_recording(cx),
            "2" if self.gif && self.recording => self
                .control
                .pause(!self.control.paused.load(Ordering::Relaxed)),
            "3" if self.gif && self.recording => {
                self.control.finish();
                self.message = "正在完成编码…".into();
            }
            "4" if self.gif && !self.locked() => self.preview_gif(cx),
            "5" if self.gif && !self.locked() => self.save_gif(cx),
            "6" if self.gif => self.copy_gif(w, cx),
            "1" if !self.gif => self.monitor(false, cx),
            "2" if !self.gif => self.monitor(true, cx),
            "3" if !self.gif && !self.locked() => self.sample(cx),
            "4" if !self.gif => self.finish_long_capture(LongFinish::Edit, cx),
            "5" if !self.gif => self.finish_long_capture(LongFinish::Copy, cx),
            "6" if !self.gif => self.finish_long_capture(LongFinish::Save, cx),
            _ => return false,
        }
        cx.notify();
        true
    }
    fn locked(&self) -> bool {
        self.recording || self.copying || self.saving || self.pending.is_some()
    }
    fn switch_mode(&mut self, mode: CaptureMode, _: &mut Window, cx: &mut Context<Self>) {
        if self.locked() || self.mode() == mode {
            return;
        }
        self.close(cx);
        app::send(cx, Event::Reselect(mode, self.display.id, self.rect));
    }
    fn mode(&self) -> CaptureMode {
        if self.gif {
            CaptureMode::Gif
        } else {
            CaptureMode::Long
        }
    }
    fn copy_complete(&mut self, result: &anyhow::Result<()>, cx: &mut Context<Self>) {
        self.copying = false;
        match result {
            Ok(()) => self.close(cx),
            Err(e) => {
                self.message = format!("复制失败：{e}");
                cx.notify();
            }
        }
    }
    fn finish_long_capture(&mut self, finish: LongFinish, cx: &mut Context<Self>) {
        if self.locked() || self.cancel.cancelled() || (self.summary.is_none() && !self.busy) {
            return;
        }
        // Include the last scroll even when Copy arrives between timer ticks.
        // A paused capture, however, must copy exactly the accumulated image.
        let final_frame = self.watch || self.auto || finish == LongFinish::Edit;
        self.watch = false;
        self.auto = false;
        self.generation += 1;
        self.pending = Some(finish);
        if self.busy || final_frame {
            self.message = "正在采集最后一帧…".into();
            if !self.busy {
                self.sample(cx);
            }
        } else {
            self.complete_long_capture(cx);
        }
        cx.notify();
    }
    fn complete_long_capture(&mut self, cx: &mut Context<Self>) {
        if self.cancel.cancelled() {
            return;
        }
        match self.pending.take() {
            Some(LongFinish::Edit) => self.export_long_capture(cx),
            Some(LongFinish::Save) => {
                if self.stitch.as_ref().is_none_or(|s| s.frames < 2) {
                    self.message = "尚未拼接到新内容，请继续滚动后再保存".into();
                } else if let Some(stitch) = self.stitch.take() {
                    let job =
                        crate::save::start(stitch, crate::save::Kind::Image, cx, |s, path, _| {
                            crate::save::write_image(&s.image, path)
                        });
                    self.await_save(job, |v, stitch| v.stitch = Some(stitch), cx);
                }
            }
            Some(LongFinish::Copy) => {
                let cancel = self.cancel.clone();
                self.copy_long(cx, move |image| {
                    NativeClipboard.write_image_cancellable(image, &cancel)
                })
            }
            None => {}
        }
    }
    fn copy_long(
        &mut self,
        cx: &mut Context<Self>,
        write: impl FnOnce(&RgbaImage) -> anyhow::Result<()> + Send + 'static,
    ) {
        let Some(stitch) = self.stitch.take() else {
            return;
        };
        self.copying = true;
        self.message = "正在复制长截图…".into();
        cx.notify();
        let worker = cx.background_executor().spawn(async move {
            let result = write(&stitch.image);
            (stitch, result)
        });
        cx.spawn(async move |this, cx| {
            let (stitch, result) = worker.await;
            let _ = this.update(cx, |v, cx| {
                v.stitch = Some(stitch);
                v.copy_complete(&result, cx);
            });
        })
        .detach();
    }
    fn export_long_capture(&mut self, cx: &mut Context<Self>) {
        if self.stitch.as_ref().is_none_or(|s| s.frames < 2) {
            self.message = "尚未拼接到新内容；请在选区内缓慢滚动，或使用自动滚动后再完成".into();
        } else if let Some(stitch) = self.stitch.take() {
            app::send(cx, Event::Edit(Arc::new(stitch.image)));
            self.close(cx);
        }
        cx.notify();
    }
    fn close(&mut self, cx: &mut Context<Self>) {
        self.close_preview(cx);
        self.control.cancel();
        self.cancel.cancel();
        self.watch = false;
        self.auto = false;
        self.generation += 1;
        app::send(cx, Event::CloseTask(self.handle));
    }
    fn close_preview(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.preview.take() {
            if cx
                .try_global::<PreviewWindow>()
                .is_some_and(|v| v.0 == Some(handle))
            {
                cx.global_mut::<PreviewWindow>().0 = None;
            }
            let _ = handle.update(cx, |_, w, cx| {
                crate::window_pool::park(crate::window_pool::Role::Preview, w, cx)
            });
            cx.notify();
        }
    }
    fn preview_gif(&mut self, cx: &mut Context<Self>) {
        if self.preview.is_some() {
            self.close_preview(cx);
            return;
        }
        let Some(path) = self.path.clone() else {
            return;
        };
        match open_preview(path, self.temporary.clone(), &self.display, self.rect, cx) {
            Ok(handle) => self.preview = Some(handle),
            Err(error) => self.message = format!("预览失败：{error}"),
        }
        cx.notify();
    }
    fn copy_gif(&mut self, w: &Window, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else {
            return;
        };
        if self.recording || self.copying {
            return;
        }
        let clipboard = match app::raw(w).and_then(snip_platform::GifClipboard::new) {
            Ok(c) => c,
            Err(e) => {
                self.message = format!("复制失败：{e}");
                cx.notify();
                return;
            }
        };
        let temporary = self.temporary.clone();
        self.copying = true;
        self.message = "正在复制 GIF…".into();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = smol::unblock(move || clipboard.write(&path)).await;
            let _ = this.update(cx, |v, cx| {
                v.copy_complete(&result, cx);
            });
            // CF_HDROP references the recording on disk. Keep it alive after
            // closing the toolbar until another item replaces the clipboard.
            #[cfg(target_os = "windows")]
            if result.is_ok() {
                let version = snip_platform::quick_clip::sequence();
                while version == snip_platform::quick_clip::sequence() {
                    smol::Timer::after(Duration::from_secs(2)).await;
                }
            }
            drop(temporary);
        })
        .detach();
    }
    fn save_gif(&mut self, cx: &mut Context<Self>) {
        let Some(source) = self.path.clone() else {
            return;
        };
        let temporary = self.temporary.clone();
        let job = crate::save::start(
            temporary,
            crate::save::Kind::Gif,
            cx,
            move |_, path, replace| save_gif_file(&source, path, replace),
        );
        self.await_save(job, |_, _| {}, cx);
    }
    fn await_save<T: 'static>(
        &mut self,
        job: Task<(T, crate::save::Outcome)>,
        restore: impl FnOnce(&mut Self, T) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.saving = true;
        self.message = "正在保存…".into();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (source, result) = job.await;
            let _ = this.update(cx, |v, cx| {
                v.saving = false;
                if v.cancel.cancelled() || cx.global::<Runtime>().capture_task != Some(v.handle) {
                    return;
                }
                if result.completed(&mut v.message) {
                    v.close(cx);
                } else {
                    restore(v, source);
                    cx.notify();
                }
            });
        })
        .detach();
    }
    fn sync_rate(&self, w: &mut Window, cx: &mut Context<Self>) {
        self.rate_input
            .update(cx, |v, cx| v.set_value(self.rate.to_string(), w, cx));
    }
    fn start_recording(&mut self, cx: &mut Context<Self>) {
        if self.recording || self.copying || !self.capture_allowed {
            return;
        }
        if cx
            .global::<Runtime>()
            .recordings
            .iter()
            .any(|c| !c.done.load(Ordering::Relaxed))
        {
            self.message = "已有录制任务，请先停止它".into();
            cx.notify();
            return;
        }
        self.close_preview(cx);
        let temporary = match tempfile::tempdir() {
            Ok(dir) => Arc::new(dir),
            Err(e) => {
                self.message = format!("无法创建录制临时目录：{e}");
                cx.notify();
                return;
            }
        };
        self.temporary = Some(temporary.clone());
        self.control = Default::default();
        cx.global_mut::<Runtime>()
            .recordings
            .retain(|c| !c.done.load(Ordering::Relaxed));
        cx.global_mut::<Runtime>()
            .recordings
            .push(self.control.clone());
        self.recording = true;
        self.message = "准备录制…".into();
        self.path = None;
        app::set_trails_visible(cx, false);
        app::refresh_tray(cx);
        let mut config = cx.global::<Runtime>().config.clone();
        config.gif.fps = self.rate;
        config.save_directory = temporary.path().to_path_buf();
        let (display, rect, excluded) = (self.display.id, self.rect, self.excluded);
        let (map, scale) = (self.display.map, self.pixels_per_point);
        let control = self.control.clone();
        let timer = control.clone();
        cx.spawn(async move |this, cx| {
            while !timer.done.load(Ordering::Relaxed) {
                smol::Timer::after(Duration::from_millis(250)).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let _keep_temporary = temporary;
            // The full-screen selection overlay is parked at the end of the UI turn.
            smol::Timer::after(Duration::from_millis(90)).await;
            for remaining in (1..=config.gif.countdown).rev() {
                if control.stop.load(Ordering::Relaxed) {
                    break;
                }
                let _ = this.update(cx, |v, cx| {
                    v.message = format!("{remaining} 秒后开始");
                    cx.notify();
                });
                smol::Timer::after(Duration::from_secs(1)).await;
            }
            if control.stop.load(Ordering::Relaxed) {
                control.done.store(true, Ordering::Relaxed);
                cx.update(|cx| {
                    restore_trails(cx);
                    app::refresh_tray(cx);
                });
                let _ = this.update(cx, |v, cx| {
                    v.recording = false;
                    v.message = "已取消录制".into();
                    cx.notify();
                });
                return;
            }
            let path = config.save_directory.join(format!(
                "DeskFacet_{}.gif",
                chrono::Local::now().format("%Y%m%d_%H%M%S_%3f")
            ));
            let directory = config.save_directory;
            let directory_result = cx
                .background_executor()
                .spawn(async move { std::fs::create_dir_all(directory) })
                .await;
            let (tx, rx) = async_channel::bounded(1);
            if let Err(error) = directory_result {
                control.done.store(true, Ordering::Relaxed);
                let _ = tx.send(Err(error.into())).await;
            } else {
                let _ = this.update(cx, |v, cx| {
                    v.message = "控制栏不会进入录制画面".into();
                    cx.notify();
                });
                let show_cursor = config.gif.show_cursor;
                let clicks = cx.update(|cx| {
                    crate::click_effects::GifClicks::begin(control.clone(), map, rect, scale, cx)
                });
                record_gif(
                    config.gif,
                    path,
                    control,
                    move || {
                        let mut frame = capture_frame(display, rect, excluded, show_cursor)?;
                        clicks.composite(&mut frame);
                        Ok(frame)
                    },
                    move |result| {
                        let _ = tx.send_blocking(result);
                    },
                );
            }
            if let Ok(result) = rx.recv().await {
                cx.update(|cx| {
                    restore_trails(cx);
                    app::refresh_tray(cx);
                });
                let _ = this.update(cx, |v, cx| {
                    v.recording = false;
                    match result {
                        Ok(path) => {
                            v.message = "录制完成，可预览、复制或保存".into();
                            v.path = Some(path);
                        }
                        Err(e) => {
                            if e.is::<snip_platform::ScreenPermissionDenied>() {
                                app::send(cx, Event::ScreenPermissionDenied);
                            }
                            v.message = format!("录制失败：{e}");
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }
    fn sample(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.copying || !self.capture_allowed || self.cancel.cancelled() {
            return;
        }
        self.busy = true;
        let (display, rect, excluded) = (self.display.id, self.rect, self.excluded);
        let mut stitch = self.stitch.take();
        let cancel = self.cancel.clone();
        let worker = cx.background_executor().spawn(async move {
            let result = (|| -> anyhow::Result<bool> {
                anyhow::ensure!(!cancel.cancelled(), "任务已取消");
                let image = capture_frame(display, rect, excluded, false)?;
                anyhow::ensure!(!cancel.cancelled(), "任务已取消");
                if let Some(s) = &mut stitch {
                    s.append(&image)
                } else {
                    stitch = Some(Stitcher::new(image, 256 * 1024 * 1024)?);
                    Ok(true)
                }
            })();
            (stitch, result)
        });
        cx.spawn(async move |this, cx| {
            let (stitch, result) = worker.await;
            let _ = this.update(cx, |v, cx| {
                v.busy = false;
                v.stitch = stitch;
                v.summary = v
                    .stitch
                    .as_ref()
                    .map(|s| (s.image.width(), s.image.height(), s.frames));
                match result {
                    Ok(changed) => {
                        let motion = v
                            .stitch
                            .as_ref()
                            .and_then(|s| s.last_motion)
                            .unwrap_or((0, 0));
                        v.empty_frames = if changed || motion != (0, 0) {
                            0
                        } else {
                            v.empty_frames + 1
                        };
                        let direction = match motion {
                            (x, _) if x > 0 => "向右",
                            (x, _) if x < 0 => "向左",
                            (_, y) if y > 0 => "向下",
                            (_, y) if y < 0 => "向上",
                            _ => "等待滚动",
                        };
                        v.message = if changed {
                            format!("已拼接 · {direction}；换方向后未扫过的区域保留透明")
                        } else {
                            format!("{direction} · 已有内容保留")
                        };
                        if v.auto && v.empty_frames >= 3 {
                            v.auto = false;
                            v.watch = false;
                            v.message = "连续未变化，自动滚动已停止；可完成导出".into();
                        }
                    }
                    Err(e) => {
                        let retryable =
                            matches!(e.downcast_ref::<StitchError>(), Some(StitchError::NoMatch))
                                && v.watch;
                        if !retryable {
                            v.auto = false;
                            v.watch = false;
                        }
                        if e.is::<snip_platform::ScreenPermissionDenied>() {
                            app::send(cx, Event::ScreenPermissionDenied);
                        }
                        v.message = e.to_string();
                    }
                }
                v.complete_long_capture(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn monitor(&mut self, automatic: bool, cx: &mut Context<Self>) {
        if self.locked() || !self.capture_allowed || self.cancel.cancelled() {
            return;
        }
        app::set_trails_visible(cx, false);
        let active = if automatic { self.auto } else { self.watch };
        self.generation += 1;
        self.auto = false;
        self.watch = false;
        if active {
            self.message = "已暂停；可继续或导出已有结果".into();
            cx.notify();
            return;
        }
        if automatic {
            self.auto = true;
        } else {
            self.watch = true;
        }
        self.message = if automatic {
            "正在自动向下滚动"
        } else {
            "正在检测滚动，请在选区内缓慢滚动"
        }
        .into();
        cx.notify();
        self.empty_frames = 0;
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            smol::Timer::after(Duration::from_millis(90)).await;
            let started = Instant::now();
            for _ in 0..600 {
                let active = this
                    .update(cx, |v, cx| {
                        if v.generation != generation
                            || (!v.auto && !v.watch)
                            || v.cancel.cancelled()
                        {
                            return false;
                        }
                        if started.elapsed() >= Duration::from_secs(300)
                            || v.stitch.as_ref().is_some_and(|s| s.frames >= 600)
                        {
                            v.auto = false;
                            v.watch = false;
                            v.message = "已达到采集时长 / 帧数上限，请完成导出".into();
                            cx.notify();
                            return false;
                        }
                        v.sample(cx);
                        true
                    })
                    .unwrap_or(false);
                if !active {
                    break;
                }
                let interval = this.read_with(cx, |v, _| v.rate).unwrap_or(450);
                smol::Timer::after(Duration::from_millis(interval as u64)).await;
                if automatic {
                    let target = this
                        .update(cx, |v, _| {
                            (v.generation == generation
                                && v.auto
                                && !v.busy
                                && !v.cancel.cancelled())
                            .then(|| {
                                v.display.map.to_desktop(ImagePoint::new(
                                    v.rect.x + v.rect.width / 2.,
                                    v.rect.y + v.rect.height / 2.,
                                ))
                            })
                        })
                        .ok()
                        .flatten();
                    if let Some(target) = target {
                        let result = cx
                            .background_executor()
                            .spawn(async move { snip_platform::scroll_at(target) })
                            .await;
                        if let Err(e) = result {
                            let _ = this.update(cx, |v, cx| {
                                v.auto = false;
                                v.watch = false;
                                v.message = e.to_string();
                                cx.notify();
                            });
                            break;
                        }
                        smol::Timer::after(Duration::from_millis(250)).await;
                    }
                }
            }
            let _ = this.update(cx, |v, cx| {
                if v.generation == generation && (v.watch || v.auto) {
                    v.watch = false;
                    v.auto = false;
                    v.message = "本轮监测已结束；可继续或导出".into();
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
}
impl Render for TaskToolbar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, measure) = if self.gif {
            let title = if self.control.paused.load(Ordering::Relaxed) && self.recording {
                "录制已暂停"
            } else if self.recording {
                "正在录制 GIF"
            } else if self.path.is_some() {
                "GIF 已就绪"
            } else {
                "GIF 录制"
            };
            (
                title,
                format!(
                    "选区 {} × {} px  ·  时长 {:.1} 秒",
                    self.rect.width as u32,
                    self.rect.height as u32,
                    self.control.elapsed_ms.load(Ordering::Relaxed) as f64 / 1000.
                ),
            )
        } else if let Some((width, height, frames)) = self.summary {
            (
                if self.busy {
                    "正在采集长截图"
                } else {
                    "长截图"
                },
                format!("{width} × {height} px  /  {frames} 段"),
            )
        } else if self.busy {
            ("正在采集长截图", "首帧".into())
        } else {
            ("长截图", "等待采集".into())
        };
        let mut controls = div()
            .h_flex()
            .items_center()
            .gap(crate::ui::spacing(cx, 4., 2.))
            .flex_wrap();
        controls = controls.child(crate::overlay::mode_buttons(
            self.mode(),
            self.locked(),
            cx,
            Self::switch_mode,
        ));
        let less = if self.gif {
            "降低帧率"
        } else {
            "缩短采集间隔"
        };
        let more = if self.gif {
            "提高帧率"
        } else {
            "延长采集间隔"
        };
        let adjust = div()
            .h_flex()
            .items_center()
            .gap(crate::ui::spacing(cx, 4., 2.))
            .child(tipped(
                "less-tip",
                less,
                Button::new("rate-minus")
                    .with_size(px(26.))
                    .ghost()
                    .icon(glyph("minus", 14.))
                    .accessibility_label(less)
                    .disabled(self.recording || self.rate <= if self.gif { 1 } else { 100 })
                    .on_click(cx.listener(|v, _, w, cx| {
                        v.rate = v
                            .rate
                            .saturating_sub(if v.gif { 1 } else { 100 })
                            .max(if v.gif { 1 } else { 100 });
                        v.sync_rate(w, cx);
                        cx.notify();
                    })),
            ))
            .child(
                div().w(px(if self.gif { 46. } else { 58. })).child(
                    Input::new(&self.rate_input)
                        .small()
                        .readonly(self.recording)
                        .aria_label(if self.gif {
                            "录制帧率 FPS"
                        } else {
                            "采集间隔毫秒"
                        }),
                ),
            )
            .child(crate::ui::detail(cx).child(if self.gif { "FPS" } else { "ms" }))
            .child(tipped(
                "more-tip",
                more,
                Button::new("rate-plus")
                    .with_size(px(26.))
                    .ghost()
                    .icon(glyph("plus", 14.))
                    .accessibility_label(more)
                    .disabled(self.recording || self.rate >= if self.gif { 30 } else { 5000 })
                    .on_click(cx.listener(|v, _, w, cx| {
                        v.rate = (v.rate + if v.gif { 1 } else { 100 }).min(if v.gif {
                            30
                        } else {
                            5000
                        });
                        v.sync_rate(w, cx);
                        cx.notify();
                    })),
            ));
        controls = controls.child(adjust);
        let locked = self.locked();
        let can_copy = if self.gif {
            self.path.is_some()
        } else {
            self.summary.is_some() || self.busy
        };
        let save = match (self.gif, cfg!(target_os = "macos")) {
            (true, true) => "保存 GIF 并关闭 (5 / ⌘S / Ctrl+S)",
            (true, false) => "保存 GIF 并关闭 (5 / Ctrl+S)",
            (false, true) => "保存长截图并关闭 (6 / ⌘S / Ctrl+S)",
            (false, false) => "保存长截图并关闭 (6 / Ctrl+S)",
        };
        let copy = match (self.gif, cfg!(target_os = "macos")) {
            (true, true) => "复制 GIF 并关闭 (6 / ⌘C / Ctrl+C)",
            (true, false) => "复制 GIF 并关闭 (6 / Ctrl+C)",
            (false, true) => "复制长截图并关闭 (5 / ⌘C / Ctrl+C)",
            (false, false) => "复制长截图并关闭 (5 / Ctrl+C)",
        };
        let action = |key: &'static str,
                      icon: &'static str,
                      label: &'static str,
                      primary: bool,
                      disabled: bool| {
            tipped(
                label,
                label,
                Button::new(key)
                    .debug_selector(move || format!("task-{icon}"))
                    .with_size(px(28.))
                    .tab_stop(true)
                    .when(primary, |b| b.primary())
                    .child(action_icon(icon, key))
                    .accessibility_label(label)
                    .disabled(disabled)
                    .on_click(cx.listener(move |v, _, w, cx| {
                        v.focus.focus(w, cx);
                        v.action(key, w, cx);
                    })),
            )
        };
        controls = controls.child(crate::ui::divider(cx));
        if self.gif {
            let paused = self.recording && self.control.paused.load(Ordering::Relaxed);
            if self.path.is_some() {
                controls = controls
                    .child(action(
                        "1",
                        "refresh-cw",
                        "重新录制 (1)",
                        false,
                        locked || !self.capture_allowed,
                    ))
                    .child(if self.preview.is_some() {
                        action("4", "eye-off", "关闭预览 (4)", false, locked)
                    } else {
                        action("4", "eye", "预览 GIF (4)", false, locked)
                    })
                    .child(action("5", "save", save, false, locked))
                    .child(action("6", "copy", copy, true, locked));
            } else {
                controls = controls
                    .child(action(
                        "1",
                        "play",
                        "开始录制 (1)",
                        !self.recording,
                        locked || !self.capture_allowed,
                    ))
                    .child(if paused {
                        action("2", "play", "继续录制 (2)", true, false)
                    } else {
                        action("2", "pause", "暂停录制 (2)", false, !self.recording)
                    })
                    .child(action(
                        "3",
                        "square",
                        "停止录制 (3)",
                        false,
                        !self.recording,
                    ));
            }
        } else {
            let unavailable = locked || !self.capture_allowed;
            controls = controls
                .child(if self.watch {
                    action("1", "pause", "暂停检测 (1)", true, unavailable)
                } else if self.summary.is_some() {
                    action("1", "play", "继续检测 (1)", true, unavailable)
                } else {
                    action("1", "play", "开始长截图 (1)", true, unavailable)
                })
                .child(if self.auto {
                    action("2", "square", "停止自动滚动 (2)", true, unavailable)
                } else {
                    action("2", "chevrons-down", "自动向下滚动 (2)", false, unavailable)
                })
                .child(action(
                    "3",
                    "camera",
                    "采一帧 (3)",
                    false,
                    self.busy || unavailable,
                ))
                .child(action(
                    "4",
                    "pencil",
                    "完成并编辑 (4)",
                    false,
                    self.summary.is_none() || unavailable,
                ))
                .child(action("5", "copy", copy, false, !can_copy || locked))
                .child(action("6", "save", save, false, !can_copy || locked));
        }
        let close = if self.recording {
            "取消录制 (Esc)"
        } else {
            "关闭控制栏 (Esc)"
        };
        controls = controls.child(div().flex_1()).child(tipped(
            "close-tip",
            close,
            Button::new("capture-task-close")
                .with_size(px(26.))
                .ghost()
                .icon(glyph("x", 16.))
                .accessibility_label(close)
                .on_click(cx.listener(|v, _, _, cx| v.close(cx))),
        ));
        crate::ui::panel(cx)
            .id("capture-controls")
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(move |v, e: &KeyDownEvent, w, cx| {
                let key = &e.keystroke;
                if crate::save::shortcut(key) {
                    if !e.is_held && can_copy && !v.locked() {
                        v.action(if v.gif { "5" } else { "6" }, w, cx);
                    }
                    w.prevent_default();
                    cx.stop_propagation();
                    return;
                }
                if can_copy
                    && !e.is_held
                    && key.key == "c"
                    && (key.modifiers.control
                        || (cfg!(target_os = "macos") && key.modifiers.platform))
                    && !key.modifiers.alt
                    && !key.modifiers.shift
                    && !v.rate_input.read(cx).focus_handle(cx).is_focused(w)
                {
                    v.action(if v.gif { "6" } else { "5" }, w, cx);
                    w.prevent_default();
                    cx.stop_propagation();
                    return;
                }
                if v.rate_input.read(cx).focus_handle(cx).is_focused(w)
                    && !v.recording
                    && e.keystroke.key != "escape"
                {
                    if e.keystroke.key == "enter" {
                        v.focus.focus(w, cx);
                        cx.stop_propagation();
                    }
                    return;
                }
                if e.is_held
                    || e.keystroke.modifiers.control
                    || e.keystroke.modifiers.platform
                    || e.keystroke.modifiers.alt
                {
                    return;
                }
                if !v.action(&e.keystroke.key, w, cx) {
                    return;
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .size_full()
            .min_w_0()
            .v_flex()
            .gap(px(6.))
            .p_2()
            .whitespace_normal()
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(crate::ui::detail(cx).child(measure)),
            )
            .child(controls)
            .child(
                crate::ui::detail(cx)
                    .id("capture-task-status")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(self.message.clone()),
            )
    }
}

struct PreviewWindow(Option<AnyWindowHandle>);
impl Global for PreviewWindow {}
pub fn closed(cx: &mut App) {
    if let Some(handle) = cx.try_global::<PreviewWindow>().and_then(|v| v.0) {
        cx.global_mut::<PreviewWindow>().0 = None;
        let _ = handle.update(cx, |_, w, cx| {
            crate::window_pool::park(crate::window_pool::Role::Preview, w, cx)
        });
    }
    if let Some(frame) = cx.try_global::<CaptureFrame>().and_then(|f| f.0) {
        cx.global_mut::<CaptureFrame>().0 = None;
        let _ = frame.update(cx, |_, w, cx| {
            crate::window_pool::park(crate::window_pool::Role::Task, w, cx)
        });
    }
    restore_trails(cx);
}

pub(crate) fn save_gif_file(
    source: &std::path::Path,
    destination: &std::path::Path,
    allow_replace: bool,
) -> anyhow::Result<()> {
    use std::io::Write;
    let parent = destination
        .parent()
        .ok_or_else(|| anyhow::anyhow!("保存目录无效"))?;
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    let mut input = std::fs::File::open(source)?;
    std::io::copy(&mut input, &mut staged)?;
    staged.flush()?;
    staged.as_file().sync_all()?;
    if allow_replace {
        staged.persist(destination).map_err(|e| e.error)?;
    } else if let Err(err) = staged.persist_noclobber(destination) {
        if err.error.kind() == std::io::ErrorKind::AlreadyExists {
            anyhow::bail!("同名 GIF 已存在，请选择其他文件名或明确选择要替换的 .gif 文件");
        }
        return Err(err.error.into());
    }
    Ok(())
}
struct GifPreview {
    texture: Option<Arc<RenderImage>>,
    message: String,
    stopped: Arc<std::sync::atomic::AtomicBool>,
    receiver: async_channel::Receiver<PreviewFrame>,
    _temporary: Option<Arc<tempfile::TempDir>>,
}
impl Drop for GifPreview {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
        // Wake a producer blocked on a full queue even if the current GIF
        // frame has a long delay and the playback task is still sleeping.
        self.receiver.close();
    }
}
impl Render for GifPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .relative()
            .bg(cx.theme().muted)
            .when_some(self.texture.clone(), |d, t| {
                d.child(img(t).size_full().object_fit(ObjectFit::Fill))
            })
            .when(self.texture.is_none() || !self.message.is_empty(), |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .p_2()
                        .child(crate::ui::image_label().px_2().py_1().child(
                            if self.message.is_empty() {
                                "正在载入 GIF 预览…".into()
                            } else {
                                self.message.clone()
                            },
                        )),
                )
            })
    }
}
type PreviewFrame = crate::animation::FrameResult;
fn preview_stream(
    path: PathBuf,
    temporary: Option<Arc<tempfile::TempDir>>,
) -> (
    async_channel::Receiver<PreviewFrame>,
    Arc<std::sync::atomic::AtomicBool>,
    std::thread::JoinHandle<()>,
) {
    let (receiver, stopped, _, _, worker) =
        crate::animation::stream(crate::animation::Source { path, temporary });
    (receiver, stopped, worker)
}
fn open_preview(
    path: PathBuf,
    temporary: Option<Arc<tempfile::TempDir>>,
    display: &CapturedDisplay,
    rect: Rect,
    cx: &mut App,
) -> anyhow::Result<AnyWindowHandle> {
    let (screen, display_id) = app::display_bounds(display, cx);
    let bounds = Bounds::new(
        screen.origin
            + point(
                px(rect.x / display.map.pixel_width as f32 * f32::from(screen.size.width)),
                px(rect.y / display.map.pixel_height as f32 * f32::from(screen.size.height)),
            ),
        size(
            px(rect.width / display.map.pixel_width as f32 * f32::from(screen.size.width)),
            px(rect.height / display.map.pixel_height as f32 * f32::from(screen.size.height)),
        ),
    );
    let (rx, stopped, _worker) = preview_stream(path, temporary.clone());
    let (handle, _) = crate::window_pool::open(
        crate::window_pool::Role::Preview,
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            kind: WindowKind::PopUp,
            focus: false,
            display_id,
            is_resizable: false,
            is_movable: false,
            ..Default::default()
        },
        cx,
        |w, cx| {
            app::apply_style(
                w,
                snip_platform::WindowStyle {
                    no_activate: true,
                    ..Default::default()
                },
            );
            #[cfg(target_os = "windows")]
            if let Ok(raw) = app::raw(w) {
                let _ = snip_platform::configure_borderless(
                    raw,
                    Rect::new(
                        f32::from(bounds.origin.x),
                        f32::from(bounds.origin.y),
                        f32::from(bounds.size.width),
                        f32::from(bounds.size.height),
                    ),
                    w.scale_factor(),
                );
            }
            let preview_handle = w.window_handle();
            cx.new(|cx| {
                let receiver = rx.clone();
                cx.spawn(async move |this, cx| {
                    while let Ok(result) = rx.recv().await {
                        let delay = match result {
                            Ok(frame) => {
                                let delay = frame.delay;
                                let texture = frame.texture;
                                if this
                                    .update(cx, |v: &mut GifPreview, cx| {
                                        if let Some(old) = v.texture.replace(texture) {
                                            app::retire_texture(preview_handle, old, cx);
                                        }
                                        cx.notify();
                                    })
                                    .is_err()
                                {
                                    break;
                                }
                                delay
                            }
                            Err(error) => {
                                let _ = this.update(cx, |v: &mut GifPreview, cx| {
                                    v.message = error;
                                    cx.notify();
                                });
                                break;
                            }
                        };
                        cx.background_executor().timer(delay).await;
                    }
                })
                .detach();
                GifPreview {
                    texture: None,
                    message: String::new(),
                    stopped,
                    receiver,
                    _temporary: temporary,
                }
            })
        },
    )?;
    cx.set_global(PreviewWindow(Some(handle)));
    Ok(handle)
}

struct CaptureFrame(Option<AnyWindowHandle>);
impl Global for CaptureFrame {}
struct RegionFrame;
impl Render for RegionFrame {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .border_2()
            .border_color(cx.theme().primary)
            .bg(transparent_black())
    }
}
fn open_region_frame(
    region: Rect,
    display_id: Option<DisplayId>,
    cx: &mut App,
) -> anyhow::Result<()> {
    // Paint entirely outside the source rectangle; even backends that only
    // exclude one control window never record this border in the selected area.
    let (handle, _) = crate::window_pool::open(
        crate::window_pool::Role::Task,
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(region.x - 2.), px(region.y - 2.)),
                size(px(region.width + 4.), px(region.height + 4.)),
            ))),
            titlebar: None,
            kind: WindowKind::PopUp,
            focus: false,
            is_resizable: false,
            is_movable: false,
            is_minimizable: false,
            display_id,
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        },
        cx,
        |w, cx| {
            app::apply_style(
                w,
                snip_platform::WindowStyle {
                    click_through: true,
                    no_activate: true,
                    ..Default::default()
                },
            );
            #[cfg(target_os = "windows")]
            if !crate::is_docs_demo()
                && let Ok(raw) = app::raw(w)
            {
                let _ = snip_platform::exclude_capture_controls(raw);
            }
            cx.new(|_| RegionFrame)
        },
    )?;
    cx.set_global(CaptureFrame(Some(handle)));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::toolbar_placement;
    use snip_core::geometry::Rect;
    #[test]
    fn gif_save_is_explicit_atomic_and_preserves_temporary_recording() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("recording.gif");
        let destination = temp.path().join("saved.gif");
        std::fs::write(&source, b"temporary recording bytes").unwrap();
        assert!(!destination.exists());
        super::save_gif_file(&source, &destination, false).unwrap();
        assert_eq!(
            std::fs::read(&source).unwrap(),
            std::fs::read(&destination).unwrap()
        );
        std::fs::write(&destination, b"old saved data").unwrap();
        assert!(super::save_gif_file(&source, &destination, false).is_err());
        assert_eq!(std::fs::read(&destination).unwrap(), b"old saved data");
        super::save_gif_file(&source, &destination, true).unwrap();
        assert_eq!(
            std::fs::read(&destination).unwrap(),
            b"temporary recording bytes"
        );
    }

    #[test]
    fn preview_stream_decodes_frames_with_timing_and_stops_on_close() {
        use image::{Delay, Frame, Rgba, RgbaImage};
        let temporary = std::sync::Arc::new(tempfile::tempdir().unwrap());
        let path = temporary.path().join("preview.gif");
        {
            let mut encoder =
                image::codecs::gif::GifEncoder::new(std::fs::File::create(&path).unwrap());
            for (color, delay) in [([255, 0, 0, 255], 40), ([0, 0, 255, 255], 80)] {
                encoder
                    .encode_frame(Frame::from_parts(
                        RgbaImage::from_pixel(4, 4, Rgba(color)),
                        0,
                        0,
                        Delay::from_numer_denom_ms(delay, 1),
                    ))
                    .unwrap();
            }
        }
        let (receiver, stopped, worker) = super::preview_stream(path, Some(temporary));
        let first = receiver.recv_blocking().unwrap().unwrap();
        assert_eq!(first.delay.as_millis(), 40);
        assert_eq!(&first.texture.as_bytes(0).unwrap()[..4], &[0, 0, 255, 255]);
        let second = receiver.recv_blocking().unwrap().unwrap();
        assert_eq!(second.delay.as_millis(), 80);
        assert_eq!(&second.texture.as_bytes(0).unwrap()[..4], &[255, 0, 0, 255]);
        stopped.store(true, std::sync::atomic::Ordering::Relaxed);
        receiver.close();
        worker.join().unwrap();
    }

    #[gpui_kit::test]
    fn gif_shortcuts_pause_and_stop_without_saving(cx: &mut gpui_kit::TestAppContext) {
        let (handle, view, rx) = fixture(cx, true);
        cx.update(|cx| {
            handle
                .update(cx, |_, w, cx| {
                    view.update(cx, |v, cx| {
                        v.recording = true;
                        v.rate_input.update(cx, |i, cx| i.focus(w, cx));
                    });
                    let _ = w.draw(cx);
                })
                .unwrap()
        });
        cx.simulate_keystrokes(handle, "2");
        cx.update(|cx| {
            assert!(
                view.read(cx)
                    .control
                    .paused
                    .load(std::sync::atomic::Ordering::Relaxed)
            )
        });
        cx.simulate_keystrokes(handle, "3");
        cx.update(|cx| {
            let v = view.read(cx);
            assert!(v.control.stop.load(std::sync::atomic::Ordering::Relaxed));
            assert!(v.path.is_none());
        });
        verify_copy_failure(cx, handle, &view);
        cx.update(|cx| view.update(cx, |v, cx| v.copy_complete(&Ok(()), cx)));
        assert!(matches!(rx.try_recv(),Ok(crate::app::Event::CloseTask(h)) if h==handle));
        assert!(rx.try_recv().is_err());
    }

    fn fixture(
        cx: &mut gpui_kit::TestAppContext,
        gif: bool,
    ) -> (
        gpui_kit::AnyWindowHandle,
        gpui_kit::Entity<super::TaskToolbar>,
        async_channel::Receiver<crate::app::Event>,
    ) {
        cx.update(gpui_kit::init);
        let rx = cx.update(crate::app::init_test_runtime);
        let (handle, view) = cx.update(|cx| {
            super::build(
                snip_platform::CapturedDisplay {
                    id: 1,
                    image: std::sync::Arc::new(image::RgbaImage::new(800, 600)),
                    map: snip_core::geometry::DisplayMap {
                        desktop: Rect::new(0., 0., 800., 600.),
                        pixel_width: 800,
                        pixel_height: 600,
                    },
                    windows: vec![],
                },
                Rect::new(20., 20., 200., 100.),
                gif,
                cx,
            )
            .unwrap()
        });
        (handle, view, rx)
    }
    fn verify_copy_failure(
        cx: &mut gpui_kit::TestAppContext,
        handle: gpui_kit::AnyWindowHandle,
        view: &gpui_kit::Entity<super::TaskToolbar>,
    ) {
        // The GPUI test window has no native clipboard owner. A copy must
        // reach that error path and leave the recording available to retry.
        cx.update(|cx| {
            handle
                .update(cx, |_, w, cx| {
                    view.update(cx, |v, cx| {
                        v.recording = false;
                        v.path = Some("test.gif".into());
                        v.focus.focus(w, cx);
                        cx.notify();
                    });
                    let _ = w.draw(cx);
                })
                .unwrap();
        });
        let assert_copy = |cx: &mut gpui_kit::TestAppContext, key: &str| {
            cx.simulate_keystrokes(handle, key);
            cx.update(|cx| {
                view.update(cx, |v, _| {
                    assert!(v.message.starts_with("复制失败"), "{}", v.message);
                    assert!(v.path.is_some());
                    v.message.clear();
                })
            });
        };
        assert_copy(cx, "ctrl-c");
        #[cfg(target_os = "macos")]
        assert_copy(cx, "cmd-c");
    }

    #[gpui_kit::test]
    fn long_capture_is_idle_and_copy_waits_for_inflight_frame(cx: &mut gpui_kit::TestAppContext) {
        let (handle, view, rx) = fixture(cx, false);
        cx.update(|cx| {
            handle
                .update(cx, |_, w, cx| {
                    view.update(cx, |v, cx| {
                        assert!(!v.watch && !v.auto && !v.busy && v.stitch.is_none());
                        v.watch = true;
                        v.busy = true;
                        cx.notify();
                    });
                    let _ = w.draw(cx);
                })
                .unwrap();
        });
        cx.simulate_keystrokes(handle, "ctrl-c");
        cx.update(|cx| {
            view.update(cx, |v, cx| {
                assert!(v.pending == Some(super::LongFinish::Copy) && !v.watch && !v.auto);
                assert!(rx.try_recv().is_err());
                v.busy = false;
                v.pending = None;
                v.stitch = Some(
                    snip_core::stitch::Stitcher::new(image::RgbaImage::new(4, 8), 4096).unwrap(),
                );
                v.copy_long(cx, |_| anyhow::bail!("clipboard busy"));
            })
        });
        cx.run_until_parked();
        cx.update(|cx| {
            view.update(cx, |v, cx| {
                assert!(v.message.contains("clipboard busy"));
                assert_eq!(v.stitch.as_ref().unwrap().image.dimensions(), (4, 8));
                assert!(rx.try_recv().is_err());
                v.copy_long(cx, |image| {
                    assert_eq!(image.dimensions(), (4, 8));
                    Ok(())
                });
            })
        });
        cx.run_until_parked();
        assert!(matches!(rx.try_recv(),Ok(crate::app::Event::CloseTask(h)) if h==handle));
    }

    #[gpui_kit::test]
    fn long_capture_export_requires_a_join(cx: &mut gpui_kit::TestAppContext) {
        let (_, view, rx) = fixture(cx, false);
        cx.update(|cx| {
            view.update(cx, |v, cx| {
                v.stitch = Some(
                    snip_core::stitch::Stitcher::new(image::RgbaImage::new(4, 4), 4096).unwrap(),
                );
                v.export_long_capture(cx);
                assert!(v.message.contains("尚未拼接"));
                assert!(rx.try_recv().is_err());
                let stitch = v.stitch.as_mut().unwrap();
                stitch.image = image::RgbaImage::new(4, 8);
                stitch.frames = 2;
                v.export_long_capture(cx);
                let Ok(crate::app::Event::Edit(image)) = rx.try_recv() else {
                    panic!("joined image was not exported");
                };
                assert_eq!(image.dimensions(), (4, 8));
            });
        });
    }

    #[test]
    fn controls_attach_to_region_right_edge_and_move_inside_at_screen_bottom() {
        let screen = Rect::new(-1440., 0., 1440., 900.);
        let region = Rect::new(-1000., 100., 600., 400.);
        let controls = toolbar_placement(region, screen, false);
        assert_eq!(controls.right(), region.right());
        assert!(controls.y > region.bottom());
        let region = Rect::new(-1000., 400., 600., 490.);
        let controls = toolbar_placement(region, screen, true);
        assert_eq!(controls.right(), region.right());
        assert!(controls.bottom() <= region.bottom());
        assert_eq!(controls.intersect(screen), controls);
    }
    #[test]
    fn controls_fit_narrow_displays_without_cutting_off_wrapped_rows() {
        let screen = Rect::new(0., 0., 360., 640.);
        let controls = toolbar_placement(screen, screen, false);
        assert!(controls.width <= 344.);
        assert_eq!(controls.height, 192.);
        assert_eq!(controls.intersect(screen), controls);
    }
}

#[cfg(test)]
mod save_tests;
