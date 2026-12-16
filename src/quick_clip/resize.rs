//! Borderless, non-activating previews cannot rely on native resize borders.
use super::Detail;
use gpui_kit::{component::ActiveTheme, prelude::*, *};

#[derive(Clone, Copy)]
pub(super) struct Resize {
    start: Point<Pixels>,
    original: Bounds<Pixels>,
    left: bool,
    top: bool,
}

impl Resize {
    fn target(&self, cursor: Point<Pixels>, work: Bounds<Pixels>) -> Bounds<Pixels> {
        let delta = cursor - self.start;
        let b = self.original;
        let min_w = px(160.).min(b.size.width);
        let min_h = px(100.).min(b.size.height);
        let (x, right) = if self.left {
            (
                (b.left() + delta.x).max(work.left()).min(b.right() - min_w),
                b.right(),
            )
        } else {
            (
                b.left(),
                (b.right() + delta.x)
                    .min(work.right())
                    .max(b.left() + min_w),
            )
        };
        let (y, bottom) = if self.top {
            (
                (b.top() + delta.y).max(work.top()).min(b.bottom() - min_h),
                b.bottom(),
            )
        } else {
            (
                b.top(),
                (b.bottom() + delta.y)
                    .min(work.bottom())
                    .max(b.top() + min_h),
            )
        };
        Bounds::new(point(x, y), size(right - x, bottom - y))
    }
}

pub(super) fn handles(mut panel: Div, cx: &Context<Detail>) -> Div {
    for (id, left, top) in [
        ("nw", true, true),
        ("ne", false, true),
        ("sw", true, false),
        ("se", false, false),
    ] {
        let cursor = if left == top {
            CursorStyle::ResizeUpLeftDownRight
        } else {
            CursorStyle::ResizeUpRightDownLeft
        };
        panel = panel.child(
            div()
                .id(id)
                .debug_selector(move || format!("clip-grip-{id}"))
                .absolute()
                .size(px(16.))
                .flex()
                .items_center()
                .justify_center()
                .when(left, |d| d.left_0())
                .when(!left, |d| d.right_0())
                .when(top, |d| d.top_0())
                .when(!top, |d| d.bottom_0())
                .cursor(cursor)
                .tooltip(|w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new("拖动调整图片预览宽高").build(w, cx)
                })
                .child(
                    div()
                        .size(px(6.))
                        .rounded(px(2.))
                        .bg(cx.theme().background)
                        .border_1()
                        .border_color(cx.theme().primary),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                        v.drag = Some(Resize {
                            start: e.position + w.bounds().origin,
                            original: w.bounds(),
                            left,
                            top,
                        });
                        cx.stop_propagation();
                        cx.notify();
                    }),
                ),
        );
    }
    let view = cx.entity().downgrade();
    panel.child(
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let moving = view.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let _ = moving.update(cx, |v, cx| {
                        let Some(drag) = v.drag else { return };
                        if !e.dragging() {
                            v.drag = None;
                            return;
                        }
                        let Some(display) = w.display(cx) else { return };
                        let next =
                            drag.target(e.position + w.bounds().origin, display.visible_bounds());
                        if next != w.bounds() {
                            #[cfg(target_os = "macos")]
                            {
                                w.resize(next.size);
                                if let Ok(raw) = crate::app::raw(w) {
                                    let _ = snip_platform::move_window(
                                        raw,
                                        next.origin.x.into(),
                                        next.origin.y.into(),
                                        w.scale_factor(),
                                    );
                                }
                            }
                            #[cfg(target_os = "windows")]
                            {
                                let handle = w.window_handle();
                                cx.defer(move |cx| {
                                    crate::window_pool::present(
                                        handle,
                                        Some(WindowBounds::Windowed(next)),
                                        false,
                                        false,
                                        cx,
                                    )
                                });
                            }
                        }
                        cx.stop_propagation();
                    });
                });
                let ending = view.clone();
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        let _ = ending.update(cx, |v, _| v.drag = None);
                    }
                });
            },
        )
        .absolute()
        .size_full(),
    )
}

#[cfg(test)]
mod tests {
    use super::Resize;
    use gpui_kit::{Bounds, point, px, size};
    #[test]
    fn corners_hold_opposite_point_and_clamp_to_work_area() {
        let work = Bounds::new(point(px(-1440.), px(26.)), size(px(1440.), px(874.)));
        let original = Bounds::new(point(px(-640.), px(100.)), size(px(300.), px(210.)));
        for left in [true, false] {
            for top in [true, false] {
                let drag = Resize {
                    start: original.center(),
                    original,
                    left,
                    top,
                };
                let delta = point(
                    px(if left { -2000. } else { 2000. }),
                    px(if top { -2000. } else { 2000. }),
                );
                let large = drag.target(drag.start + delta, work);
                assert_eq!(work.intersect(&large), large);
                assert!(
                    large.size.width > original.size.width
                        && large.size.height > original.size.height
                );
                assert_eq!(
                    if left { large.right() } else { large.left() },
                    if left {
                        original.right()
                    } else {
                        original.left()
                    }
                );
                assert_eq!(
                    if top { large.bottom() } else { large.top() },
                    if top {
                        original.bottom()
                    } else {
                        original.top()
                    }
                );
                let small = drag.target(drag.start - delta, work);
                assert_eq!(small.size, size(px(160.), px(100.)));
                let wide = drag.target(drag.start + point(delta.x, px(0.)), work);
                assert_eq!(wide.size.height, original.size.height);
            }
        }
    }
}
