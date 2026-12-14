//! Event-driven, click-through desktop overlays. The animation stops scheduling
//! frames when the last click expires. No polling or disk history is needed.
use crate::{
    app::{self, Runtime},
    window_pool::{self, Role},
};
use gpui_kit::{prelude::*, *};
use snip_core::{
    clicks::{self, Animation, Click, Shape},
    geometry::{DisplayMap, Point as Position, Rect},
    recording::RecordingControl,
};
use std::{
    sync::{Arc, Mutex, Weak, atomic::Ordering},
    time::Instant,
};

#[derive(Default)]
struct Desktop {
    monitor: Option<snip_platform::ClickMonitor>,
    views: Vec<(AnyWindowHandle, Entity<Overlay>)>,
    recording: Weak<GifClicks>,
    capturing: bool,
}
impl Global for Desktop {}

struct Overlay {
    animation: Animation,
    visible: bool,
}

impl Render for Overlay {
    fn render(&mut self, w: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        self.animation.expire(now);
        if !self.animation.is_empty() {
            w.request_animation_frame();
        }
        let clicks = self.animation.clone();
        canvas(
            |_, _, _| (),
            move |bounds, _, w, _| {
                for click in clicks.iter() {
                    let p = click.position;
                    paint(
                        &click.button,
                        click.progress(now),
                        bounds.origin + point(px(p.x), px(p.y)),
                        w,
                    );
                }
            },
        )
        .size_full()
    }
}

pub fn paint(button: &clicks::Button, progress: f32, origin: Point<Pixels>, w: &mut Window) {
    let at = |p: Position| origin + point(px(p.x), px(p.y));
    button.paint(progress, |shape, color| {
        let color = rgba(u32::from_be_bytes(color));
        match shape {
            Shape::Circle(p, r, width) => {
                let bounds = Bounds::new(at(p) - point(px(r), px(r)), size(px(2. * r), px(2. * r)));
                let quad = if width > 0. {
                    outline(bounds, color, BorderStyle::Solid).border_widths(px(width))
                } else {
                    fill(bounds, color)
                };
                w.paint_quad(quad.corner_radii(px(r)));
            }
            Shape::Polygon(points) => {
                let mut path = PathBuilder::fill();
                path.move_to(at(points[0]));
                for p in &points[1..] {
                    path.line_to(at(*p));
                }
                path.close();
                if let Ok(path) = path.build() {
                    w.paint_path(path, color);
                }
            }
        }
    });
}

pub fn active(cx: &App) -> bool {
    cx.try_global::<Desktop>()
        .is_some_and(|d| d.monitor.is_some())
}

pub fn stop(cx: &mut App) {
    if !active(cx) {
        return;
    }
    let desktop = cx.global_mut::<Desktop>();
    desktop.monitor = None;
    for (handle, _) in std::mem::take(&mut desktop.views) {
        let _ = handle.update(cx, |_, w, cx| window_pool::park(Role::Trail, w, cx));
    }
}

pub fn sync(cx: &mut App) {
    let config = &cx.global::<Runtime>().config.clicks;
    let off = !config.enabled || config.buttons.iter().all(|b| !b.enabled);
    if (off || !config.in_gif)
        && let Some(session) = cx
            .try_global::<Desktop>()
            .and_then(|d| d.recording.upgrade())
        && let Ok(mut animation) = session.animation.lock()
    {
        *animation = Animation::default();
    }
    if off {
        stop(cx);
        return;
    }
    let capturing = cx.default_global::<Desktop>().capturing;
    if !active(cx) {
        let (tx, rx) = async_channel::bounded(64);
        let monitor = match snip_platform::watch_clicks(move |index, p| {
            let _ = tx.try_send((index, p, Instant::now()));
        }) {
            Ok(monitor) => monitor,
            Err(e) => {
                app::status(cx, format!("无法启用鼠标点击特效：{e}"));
                return;
            }
        };
        cx.global_mut::<Desktop>().monitor = Some(monitor);
        for display in cx.displays() {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(display.bounds())),
                display_id: Some(display.id()),
                titlebar: None,
                kind: WindowKind::PopUp,
                focus: false,
                is_resizable: false,
                is_movable: false,
                is_minimizable: false,
                window_background: WindowBackgroundAppearance::Transparent,
                ..Default::default()
            };
            // Same native window requirements and reuse pool as the mouse trail.
            match window_pool::open(Role::Trail, options, cx, |w, cx| {
                app::apply_style(
                    w,
                    snip_platform::WindowStyle {
                        click_through: true,
                        no_activate: true,
                        desktop_overlay: true,
                        ..Default::default()
                    },
                );
                cx.new(|_| Overlay {
                    animation: Animation::default(),
                    visible: true,
                })
            }) {
                Ok(view) => cx.global_mut::<Desktop>().views.push(view),
                Err(e) => app::status(cx, format!("点击特效窗口创建失败：{e}")),
            }
        }
        cx.spawn(async move |cx| {
            while let Ok((index, p, start)) = rx.recv().await {
                cx.update(|cx| press(index, p, start, cx));
            }
        })
        .detach();
    }
    set_capture_visible(cx, !capturing);
}

pub fn set_capture_visible(cx: &mut App, show: bool) {
    let state = cx.default_global::<Desktop>();
    state.capturing = !show;
    let views = state.views.clone();
    #[cfg(target_os = "windows")]
    let share = cx.global::<Runtime>().config.clicks.show_in_capture;
    for (handle, view) in views {
        let _ = handle.update(cx, |_, w, cx| {
            #[cfg(target_os = "windows")]
            let visible = match app::raw(w)
                .and_then(|h| snip_platform::set_capture_excluded(h, !show || !share))
            {
                Ok(()) => true,
                Err(_) => show && share,
            };
            #[cfg(target_os = "macos")]
            let visible = {
                if let Ok(raw) = app::raw(w) {
                    let _ = snip_platform::show_window(raw, show);
                }
                show
            };
            view.update(cx, |o, cx| {
                o.visible = visible;
                if !visible {
                    o.animation = Animation::default();
                }
                cx.notify();
            });
        });
    }
}

fn press(index: usize, position: Position, start: Instant, cx: &mut App) {
    let config = &cx.global::<Runtime>().config.clicks;
    let Some(button) = config.effect(index) else {
        return;
    };
    let click = Click {
        position,
        button: button.clone(),
        start,
    };
    let desktop = cx.global::<Desktop>();
    if config.in_gif
        && let Some(recording) = desktop.recording.upgrade()
    {
        recording.push(click.clone());
    }
    for (handle, view) in desktop.views.clone() {
        if !view.read(cx).visible {
            continue;
        }
        let _ = handle.update(cx, |_, w, cx| {
            #[cfg(target_os = "windows")]
            let Ok(local) = app::raw(w)
                .and_then(|h| snip_platform::desktop_to_client(h, position, w.scale_factor()))
            else {
                return;
            };
            #[cfg(target_os = "macos")]
            let local = {
                let origin = w.bounds().origin;
                Position::new(
                    position.x - f32::from(origin.x),
                    position.y - f32::from(origin.y),
                )
            };
            let size = w.viewport_size();
            if local.x < 0.
                || local.y < 0.
                || local.x >= f32::from(size.width)
                || local.y >= f32::from(size.height)
            {
                return;
            }
            #[cfg(target_os = "windows")]
            if let Ok(raw) = app::raw(w) {
                let _ = snip_platform::raise_overlay(raw);
            }
            view.update(cx, |v, cx| {
                v.animation.push(Click {
                    position: local,
                    ..click.clone()
                });
                cx.notify();
            });
        });
    }
}

/// Only the recording worker owns a strong reference. A cancelled recording
/// cannot leak its events into the next one.
pub struct GifClicks {
    animation: Mutex<Animation>,
    control: RecordingControl,
    start: Instant,
    map: DisplayMap,
    rect: Rect,
    scale: f32,
}
impl GifClicks {
    pub fn begin(
        control: RecordingControl,
        map: DisplayMap,
        rect: Rect,
        scale: f32,
        cx: &mut App,
    ) -> Arc<Self> {
        let session = Arc::new(Self {
            animation: Mutex::default(),
            control,
            start: Instant::now(),
            map,
            rect,
            scale,
        });
        cx.default_global::<Desktop>().recording = Arc::downgrade(&session);
        session
    }
    fn push(&self, click: Click) {
        if click.start >= self.start
            && !self.control.paused.load(Ordering::Relaxed)
            && !self.control.stop.load(Ordering::Relaxed)
            && self.rect.contains(self.map.to_image(click.position))
            && let Ok(mut animation) = self.animation.lock()
        {
            animation.push(click);
        }
    }
    pub fn composite(&self, frame: &mut image::RgbaImage) {
        let now = Instant::now();
        let active = {
            let Ok(mut animation) = self.animation.lock() else {
                return;
            };
            animation.expire(now);
            if animation.is_empty() {
                return;
            }
            animation.clone()
        };
        clicks::composite(frame, &active, now, self.map, self.rect, self.scale);
    }
}

#[cfg(test)]
mod tests {
    use super::{Click, DisplayMap, GifClicks, Instant, Mutex, Position, Rect};
    use snip_core::clicks::ClickConfig;
    #[test]
    fn gif_ignores_countdown_pause_stop_and_outside_presses() {
        let start = Instant::now();
        let session = GifClicks {
            animation: Mutex::default(),
            control: Default::default(),
            start,
            map: DisplayMap {
                desktop: Rect::new(-100., 0., 100., 100.),
                pixel_width: 200,
                pixel_height: 200,
            },
            rect: Rect::new(80., 80., 40., 40.),
            scale: 2.,
        };
        let click = Click {
            start,
            position: Position::new(-50., 50.),
            button: ClickConfig::default().buttons[0].clone(),
        };
        session.push(Click {
            start: start - std::time::Duration::from_millis(1),
            ..click.clone()
        });
        session.push(Click {
            position: Position::new(-39., 50.),
            ..click.clone()
        });
        session.control.pause(true);
        session.push(click.clone());
        session.control.pause(false);
        session.push(click.clone());
        session.control.finish();
        session.push(click);
        assert_eq!(session.animation.lock().unwrap().iter().count(), 1);
    }
}
