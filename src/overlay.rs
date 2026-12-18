use crate::{
    app::{self, Event},
    ui as design,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    component::{
        button::*,
        input::{Input, InputState},
        *,
    },
    *,
};
use snip_core::geometry::{Point as ImagePoint, Rect, SelectionHandle, resize_selection, snap_at};
use snip_platform::CapturedDisplay;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureMode {
    Screenshot,
    Long,
    Gif,
}

pub(crate) fn mode_buttons<V: 'static>(
    current: CaptureMode,
    locked: bool,
    cx: &Context<V>,
    select: impl Fn(&mut V, CaptureMode, &mut Window, &mut Context<V>) + Copy + 'static,
) -> Div {
    use CaptureMode::*;
    let mut group = div().h_flex().gap(px(2.)).flex_shrink_0();
    for (i, (mode, icon, key, label)) in [
        (Screenshot, "frame", "S", "截图标注 (S)"),
        (Gif, "video", "G", "录制 GIF (G)"),
        (Long, "gallery-vertical-end", "L", "长截图 (L)"),
    ]
    .into_iter()
    .enumerate()
    {
        let active = current == mode;
        let tip = if active {
            format!("当前模式 · {label}")
        } else if locked {
            format!("{label} · 请先停止录制或等待导出完成")
        } else {
            label.to_owned()
        };
        group = group.child(design::tipped(
            ("mode-tip", i),
            tip,
            Button::new(("capture-mode", i))
                .with_size(px(28.))
                .tab_stop(true)
                .when(active, |b| b.primary())
                .when(!active, |b| b.ghost())
                .selected(active)
                .disabled(locked && !active)
                .accessibility_label(label)
                .child(crate::task_toolbar::action_icon(icon, key))
                .on_click(cx.listener(move |v, _, w, cx| {
                    if !active && !locked {
                        select(v, mode, w, cx);
                    }
                })),
        ));
    }
    group
}

pub struct Overlay {
    display: CapturedDisplay,
    active: bool,
    texture: std::sync::Arc<RenderImage>,
    mode: CaptureMode,
    rates: [Option<Entity<InputState>>; 2],
    anchor: Option<ImagePoint>,
    moving: Option<(ImagePoint, Rect)>,
    selection: Option<Rect>,
    hover: ImagePoint,
    focus: FocusHandle,
    editor: Option<Entity<crate::editor::EditorView>>,
    resizing: Option<(SelectionHandle, Rect)>,
    editing_rect: Option<Rect>,
}
impl Overlay {
    pub fn open(
        display: CapturedDisplay,
        mode: CaptureMode,
        cx: &mut App,
    ) -> anyhow::Result<AnyWindowHandle> {
        let texture = app::texture(&display.image);
        let cursor = snip_platform::cursor_position()?;
        Self::open_prepared(display, texture, mode, cursor, true, cx).map(|(handle, _)| handle)
    }
    pub fn open_prepared(
        display: CapturedDisplay,
        texture: std::sync::Arc<RenderImage>,
        mode: CaptureMode,
        cursor: ImagePoint,
        active: bool,
        cx: &mut App,
    ) -> anyhow::Result<(AnyWindowHandle, Entity<Self>)> {
        let hover = display.map.to_image(cursor);
        let (bounds, display_id) = app::display_bounds(&display, cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id,
            titlebar: None,
            kind: WindowKind::Normal,
            focus: active,
            is_resizable: false,
            is_minimizable: false,
            is_movable: false,
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        };
        if active {
            cx.activate(true);
        }
        let (handle, view) = crate::window_pool::open(
            crate::window_pool::Role::Capture,
            options,
            cx,
            |window, cx| {
                if crate::is_docs_demo() {
                    window.set_window_title("DeskFacet · 区域截图");
                }
                app::apply_style(
                    window,
                    snip_platform::WindowStyle {
                        desktop_overlay: true,
                        ..Default::default()
                    },
                );
                let focus = cx.focus_handle();
                if active {
                    focus.focus(window, cx);
                }
                cx.new(|_| Self {
                    texture,
                    display,
                    active,
                    mode,
                    rates: Default::default(),
                    anchor: None,
                    moving: None,
                    selection: None,
                    hover,
                    focus,
                    editor: None,
                    resizing: None,
                    editing_rect: None,
                })
            },
        )?;
        if active {
            handle.update(cx, |_, w, _| {
                let view = view.downgrade();
                w.on_next_frame(move |w, cx| {
                    let _ = view.update(cx, |v, cx| {
                        if v.active && v.editor.is_none() {
                            v.focus.focus(w, cx);
                            if !w.is_window_active() {
                                w.activate_window();
                            }
                        }
                    });
                });
                w.refresh();
            })?;
        }
        if active
            && (std::env::args().any(|a| a == "--smoke-test")
                || (crate::is_docs_demo()
                    && std::env::args().any(|a| {
                        matches!(
                            a.as_str(),
                            "annotation"
                                | "text-entry"
                                | "text-committed"
                                | "ocr-result"
                                | "ocr-preview"
                                | "ocr-code"
                                | "watermark"
                                | "watermark-image"
                        )
                    })))
        {
            handle.update(cx, |_, w, cx| {
                view.update(cx, |v, cx| {
                    let width = v.display.image.width() as f32;
                    let height = v.display.image.height() as f32;
                    if width > 0. && height > 0. {
                        v.selection = Some(Rect::new(
                            width * 0.1,
                            height * 0.1,
                            width * 0.5,
                            height * 0.5,
                        ));
                        v.begin_edit(w, cx);
                        if let Some(editor) = &v.editor {
                            editor.update(cx, |v, cx| {
                                v.choose_tool(snip_core::annotation::Tool::Arrow, w, cx);
                                #[cfg(debug_assertions)]
                                if crate::is_docs_demo()
                                    && std::env::args().any(|a| a == "annotation")
                                {
                                    v.fixture_annotation(cx);
                                }
                                #[cfg(debug_assertions)]
                                if crate::is_docs_demo()
                                    && let Some(commit) =
                                        std::env::args().find_map(|arg| match arg.as_str() {
                                            "text-entry" => Some(false),
                                            "text-committed" => Some(true),
                                            _ => None,
                                        })
                                {
                                    v.fixture_inline_text(commit, w, cx);
                                }
                                if crate::is_docs_demo()
                                    && std::env::args().any(|a| a == "ocr-result")
                                {
                                    v.recognize(cx);
                                }
                                #[cfg(debug_assertions)]
                                if crate::is_docs_demo()
                                    && std::env::args().any(|a| {
                                        matches!(a.as_str(), "watermark" | "watermark-image")
                                    })
                                {
                                    v.fixture_watermark(
                                        std::env::args().any(|a| a == "watermark-image"),
                                        w,
                                        cx,
                                    );
                                }
                                #[cfg(debug_assertions)]
                                if crate::is_docs_demo()
                                    && std::env::args().any(|a| a == "ocr-preview")
                                {
                                    v.fixture_ocr_result(cx);
                                }
                                #[cfg(debug_assertions)]
                                if crate::is_docs_demo()
                                    && std::env::args().any(|a| a == "ocr-code")
                                {
                                    v.fixture_ocr_text(
                                        concat!(
                                            "{\n",
                                            "  \"welcome\": \"你好，{name}\",\n",
                                            "  \"items\": \"共 {{count}} 项\",\n",
                                            "  \"locales\": [\"zh-CN\", \"en-US\"],\n",
                                            "  \"enabled\": true\n",
                                            "}",
                                        ),
                                        cx,
                                    );
                                }
                            });
                        }
                        tracing::info!(
                            "SMOKE entered screenshot editor with arrow toolbar and ColorPicker"
                        );
                    }
                })
            })?;
        }
        Ok((handle, view))
    }
    pub(crate) fn can_switch_display(&self) -> bool {
        self.selection.is_none() && self.anchor.is_none() && self.editor.is_none()
    }
    pub(crate) fn activate_at(
        &mut self,
        cursor: ImagePoint,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.active = true;
        self.hover = self.display.map.to_image(cursor);
        self.focus.focus(w, cx);
        if !w.is_window_active() {
            w.activate_window();
        }
        cx.notify();
    }
    pub(crate) fn deactivate(&mut self, cx: &mut Context<Self>) {
        self.active = false;
        cx.notify();
    }
    fn accept_pointer(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.active {
            return true;
        }
        if !app::claim_capture_display(self.display.id, cx) {
            return false;
        }
        let cursor = self
            .display
            .map
            .to_desktop(self.image_point(position, window));
        self.activate_at(cursor, window, cx);
        true
    }
    #[cfg(test)]
    pub(crate) fn is_active(&self) -> bool {
        self.active
    }
    #[cfg(test)]
    pub(crate) fn display_id(&self) -> u32 {
        self.display.id
    }
    fn editing(&self) -> bool {
        self.mode == CaptureMode::Screenshot && self.editor.is_some()
    }
    pub(crate) fn restore_selection(&mut self, r: Rect, w: &mut Window, cx: &mut Context<Self>) {
        self.selection = Some(r);
        if self.mode == CaptureMode::Screenshot {
            self.begin_edit(w, cx);
        }
        cx.notify();
    }
    fn change_mode(&mut self, mode: CaptureMode, w: &mut Window, cx: &mut Context<Self>) {
        if self.mode == mode || self.resizing.is_some() {
            return;
        }
        self.mode = mode;
        if mode == CaptureMode::Screenshot {
            if self.editor.is_some() && self.editing_rect != self.selection {
                self.apply_resized_selection(w, cx);
            }
            self.begin_edit(w, cx);
            if let Some(editor) = &self.editor {
                cx.set_global(crate::editor::ActiveCaptureEditor(editor.downgrade()));
                editor.update(cx, |v, cx| v.focus_canvas(w, cx));
            }
        } else {
            if cx
                .try_global::<crate::editor::ActiveCaptureEditor>()
                .is_some()
            {
                cx.remove_global::<crate::editor::ActiveCaptureEditor>();
            }
            self.focus.focus(w, cx);
        }
        cx.notify();
    }
    fn begin_edit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.editor.is_some() {
            return;
        }
        let Some(r) = self.selection.or_else(|| self.candidate()) else {
            return;
        };
        self.selection = Some(r);
        self.editing_rect = Some(r);
        let (x, y, width, height) =
            r.pixel_bounds(self.display.image.width(), self.display.image.height());
        if width == 0 || height == 0 {
            return;
        }
        let image = std::sync::Arc::new(
            image::imageops::crop_imm(&*self.display.image, x, y, width, height).to_image(),
        );
        let transform = crate::editor::identity(&image);
        let doc = snip_core::annotation::Document::new(image.clone());
        let size = size(
            px(r.width / self.display.image.width() as f32 * f32::from(w.viewport_size().width)),
            px(r.height / self.display.image.height() as f32 * f32::from(w.viewport_size().height)),
        );
        self.editor = Some(cx.new(|cx| {
            crate::editor::EditorView::new(
                doc,
                transform,
                crate::editor::EditorHost::Capture,
                image,
                Bounds::new(
                    point(
                        px(r.x / self.display.image.width() as f32
                            * f32::from(w.viewport_size().width)),
                        px(r.y / self.display.image.height() as f32
                            * f32::from(w.viewport_size().height)),
                    ),
                    size,
                ),
                w,
                cx,
            )
        }));
        if let Some(editor) = &self.editor {
            cx.set_global(crate::editor::ActiveCaptureEditor(editor.downgrade()));
            cx.subscribe_in(editor, w, |v, _, mode: &CaptureMode, w, cx| {
                v.change_mode(*mode, w, cx);
            })
            .detach();
        }
        cx.notify();
    }
    fn apply_resized_selection(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = self.selection else {
            return;
        };
        let (x, y, width, height) =
            r.pixel_bounds(self.display.image.width(), self.display.image.height());
        if width == 0 || height == 0 {
            return;
        }
        let r = Rect::new(x as f32, y as f32, width as f32, height as f32);
        self.selection = Some(r);
        if self.mode == CaptureMode::Screenshot
            && let Some(editor) = &self.editor
        {
            let old = self.editing_rect.unwrap_or(r);
            let (old_x, old_y, _, _) =
                old.pixel_bounds(self.display.image.width(), self.display.image.height());
            let image = std::sync::Arc::new(
                image::imageops::crop_imm(&*self.display.image, x, y, width, height).to_image(),
            );
            let sx = f32::from(w.viewport_size().width) / self.display.image.width() as f32;
            let sy = f32::from(w.viewport_size().height) / self.display.image.height() as f32;
            let bounds = Bounds::new(
                point(px(r.x * sx), px(r.y * sy)),
                size(px(r.width * sx), px(r.height * sy)),
            );
            editor.update(cx, |v, cx| {
                v.reframe_capture(
                    image,
                    old_x as f32 - x as f32,
                    old_y as f32 - y as f32,
                    bounds,
                    w,
                    cx,
                )
            });
            self.editing_rect = Some(r);
        }
        cx.notify();
    }
    fn resize_handles(&self, ui: Rect, cx: &mut Context<Self>) -> Vec<AnyElement> {
        use SelectionHandle::*;
        [
            (NorthWest, ui.x, ui.y, CursorStyle::ResizeUpLeftDownRight),
            (North, ui.x + ui.width / 2., ui.y, CursorStyle::ResizeUpDown),
            (
                NorthEast,
                ui.right(),
                ui.y,
                CursorStyle::ResizeUpRightDownLeft,
            ),
            (
                East,
                ui.right(),
                ui.y + ui.height / 2.,
                CursorStyle::ResizeLeftRight,
            ),
            (
                SouthEast,
                ui.right(),
                ui.bottom(),
                CursorStyle::ResizeUpLeftDownRight,
            ),
            (
                South,
                ui.x + ui.width / 2.,
                ui.bottom(),
                CursorStyle::ResizeUpDown,
            ),
            (
                SouthWest,
                ui.x,
                ui.bottom(),
                CursorStyle::ResizeUpRightDownLeft,
            ),
            (
                West,
                ui.x,
                ui.y + ui.height / 2.,
                CursorStyle::ResizeLeftRight,
            ),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (handle, x, y, cursor))| {
            div()
                .id(("selection-resize", i))
                .absolute()
                .left(px(x - 5.))
                .top(px(y - 5.))
                .size(px(10.))
                .cursor(cursor)
                .child(
                    div()
                        .absolute()
                        .inset(px(2.))
                        .bg(rgb(design::IMAGE_HANDLE))
                        .border_1()
                        .border_color(cx.theme().primary),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |v, _, _, cx| {
                        if let Some(r) = v.selection {
                            v.resizing = Some((handle, r));
                            v.anchor = None;
                            v.moving = None;
                            cx.notify();
                        }
                        cx.stop_propagation();
                    }),
                )
                .into_any_element()
        })
        .collect()
    }
    fn image_point(&self, p: Point<Pixels>, window: &Window) -> ImagePoint {
        let s = window.viewport_size();
        ImagePoint::new(
            f32::from(p.x) * self.display.image.width() as f32 / f32::from(s.width),
            f32::from(p.y) * self.display.image.height() as f32 / f32::from(s.height),
        )
    }
    fn candidate(&self) -> Option<Rect> {
        let desktop = self.display.map.to_desktop(self.hover);
        let r = snap_at(desktop, &self.display.windows, self.display.map.desktop)?;
        let a = self.display.map.to_image(ImagePoint::new(r.x, r.y));
        let b = self
            .display
            .map
            .to_image(ImagePoint::new(r.right(), r.bottom()));
        Some(Rect::from_points(a, b))
    }
    fn finish(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.mode, CaptureMode::Screenshot) {
            self.begin_edit(w, cx);
            return;
        }
        let Some(r) = self.selection.or_else(|| self.candidate()) else {
            return;
        };
        if self.selection.is_none() {
            self.selection = Some(r);
            cx.notify();
            return;
        }
        let (x, y, width, height) =
            r.pixel_bounds(self.display.map.pixel_width, self.display.map.pixel_height);
        if width == 0 || height == 0 {
            return;
        }
        let rect = Rect::new(x as f32, y as f32, width as f32, height as f32);
        let gif = self.mode == CaptureMode::Gif;
        let rate = self
            .rate_input(w, cx)
            .read(cx)
            .value()
            .parse::<u32>()
            .unwrap_or_else(|_| self.default_rate(cx));
        let rate = if gif {
            rate.clamp(1, 30)
        } else {
            rate.clamp(100, 5000)
        };
        app::send(cx, Event::StartTask(self.display.clone(), rect, gif, rate));
    }
    fn default_rate(&self, cx: &App) -> u32 {
        if self.mode == CaptureMode::Gif {
            cx.try_global::<app::Runtime>()
                .map_or(15, |rt| rt.config.gif.fps)
        } else {
            450
        }
    }
    fn rate_input(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        let idx = usize::from(self.mode == CaptureMode::Long);
        let rate = self.default_rate(cx);
        self.rates[idx]
            .get_or_insert_with(|| {
                cx.new(|cx| InputState::new(w, cx).default_value(rate.to_string()))
            })
            .clone()
    }
    fn rate_focused(&self, w: &Window, cx: &App) -> bool {
        self.rates
            .iter()
            .flatten()
            .any(|input| input.read(cx).focus_handle(cx).is_focused(w))
    }
    fn select_all(&mut self, cx: &mut Context<Self>) {
        self.selection = Some(Rect::new(
            0.,
            0.,
            self.display.map.pixel_width as f32,
            self.display.map.pixel_height as f32,
        ));
        cx.notify();
    }
}
impl Render for Overlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = window.viewport_size();
        let sx = f32::from(s.width) / self.display.image.width() as f32;
        let sy = f32::from(s.height) / self.display.image.height() as f32;
        let region = if self.active {
            self.selection.or_else(|| self.candidate())
        } else {
            None
        };
        let r = region.unwrap_or_default();
        let ui = Rect::new(r.x * sx, r.y * sy, r.width * sx, r.height * sy);
        let clear = if self.active && self.selection.is_some() {
            ui
        } else {
            Rect::default()
        };
        let color = *self.display.image.get_pixel(
            (self.hover.x.max(0.) as u32).min(self.display.image.width() - 1),
            (self.hover.y.max(0.) as u32).min(self.display.image.height() - 1),
        );
        let (_, _, width, height) =
            r.pixel_bounds(self.display.map.pixel_width, self.display.map.pixel_height);
        let guide = format!("{width} × {height} px");
        let accent = cx.theme().primary;
        let mut root = div()
            .id("capture-overlay")
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .cursor_crosshair()
            .child(
                img(self.texture.clone())
                    .size_full()
                    .object_fit(ObjectFit::Fill),
            )
            .child(
                canvas(
                    move |_, _, _| (),
                    move |bounds, _, w, _| {
                        let wdt = f32::from(bounds.size.width);
                        let hgt = f32::from(bounds.size.height);
                        let dark = rgba(design::CAPTURE_SCRIM);
                        for (x, y, width, height) in [
                            (0., 0., wdt, clear.y),
                            (0., clear.bottom(), wdt, hgt - clear.bottom()),
                            (0., clear.y, clear.x, clear.height),
                            (clear.right(), clear.y, wdt - clear.right(), clear.height),
                        ] {
                            if width > 0. && height > 0. {
                                w.paint_quad(fill(
                                    Bounds::new(point(px(x), px(y)), size(px(width), px(height))),
                                    dark,
                                ));
                            }
                        }
                        if region.is_some() {
                            w.paint_quad(outline(
                                Bounds::new(
                                    point(px(ui.x), px(ui.y)),
                                    size(px(ui.width), px(ui.height)),
                                ),
                                accent,
                                BorderStyle::Solid,
                            ));
                        }
                    },
                )
                .absolute()
                .inset_0()
                .size_full(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, w, cx| {
                    if !this.accept_pointer(e.position, w, cx) {
                        cx.defer(app::restore_capture_focus);
                        return;
                    }
                    if this.editing() {
                        return;
                    }
                    this.focus.focus(w, cx);
                    let p = this.image_point(e.position, w);
                    this.hover = p;
                    if let Some(r) = this.selection.filter(|r| r.contains(p)) {
                        this.moving = Some((p, r));
                        this.anchor = None;
                    } else {
                        this.moving = None;
                        this.anchor = Some(p);
                        this.selection = None;
                    }
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, w, cx| {
                if (!this.active && e.dragging()) || !this.accept_pointer(e.position, w, cx) {
                    return;
                }
                let p = this.image_point(e.position, w);
                if let Some((handle, r)) = this.resizing {
                    this.selection = Some(resize_selection(
                        r,
                        handle,
                        p,
                        Rect::new(
                            0.,
                            0.,
                            this.display.image.width() as f32,
                            this.display.image.height() as f32,
                        ),
                    ));
                    cx.notify();
                    return;
                }
                if this.editing() {
                    return;
                }
                this.hover = p;
                if e.dragging() {
                    if let Some((a, r)) = this.moving {
                        let x = (r.x + p.x - a.x)
                            .clamp(0., this.display.image.width() as f32 - r.width);
                        let y = (r.y + p.y - a.y)
                            .clamp(0., this.display.image.height() as f32 - r.height);
                        this.selection = Some(Rect::new(x, y, r.width, r.height));
                    } else if let Some(a) = this.anchor {
                        this.selection = Some(Rect::from_points(a, p).intersect(Rect::new(
                            0.,
                            0.,
                            this.display.image.width() as f32,
                            this.display.image.height() as f32,
                        )));
                    }
                }
                cx.notify();
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, w, cx| {
                    if !this.active {
                        return;
                    }
                    if this.resizing.take().is_some() {
                        this.apply_resized_selection(w, cx);
                        return;
                    }
                    if this.editing() || (this.moving.is_none() && this.anchor.is_none()) {
                        return;
                    }
                    this.anchor = None;
                    this.moving = None;
                    if this.selection.is_none_or(|r| r.width < 3. || r.height < 3.) {
                        this.selection = this.candidate();
                    }
                    if matches!(this.mode, CaptureMode::Screenshot) {
                        this.begin_edit(w, cx);
                    }
                    cx.notify();
                }),
            )
            .capture_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| {
                if !this.editing()
                    && !e.is_held
                    && e.keystroke.key == "enter"
                    && this.rate_focused(w, cx)
                {
                    this.finish(w, cx);
                    w.prevent_default();
                    cx.stop_propagation();
                } else if e.keystroke.key == "escape"
                    && (!this.editing() || this.resizing.is_some())
                {
                    app::close_overlays(cx);
                    cx.stop_propagation();
                }
            }))
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| {
                if !this.active {
                    return;
                }
                if this.editing() {
                    if e.keystroke.modifiers.shift
                        && this
                            .editor
                            .as_ref()
                            .is_some_and(|v| v.read(cx).canvas_focused(w))
                        && let Some(r) = this.selection
                    {
                        let p = match e.keystroke.key.as_str() {
                            "left" => Some(ImagePoint::new(r.right() - 1., r.bottom())),
                            "right" => Some(ImagePoint::new(r.right() + 1., r.bottom())),
                            "up" => Some(ImagePoint::new(r.right(), r.bottom() - 1.)),
                            "down" => Some(ImagePoint::new(r.right(), r.bottom() + 1.)),
                            _ => None,
                        };
                        if let Some(p) = p {
                            this.selection = Some(resize_selection(
                                r,
                                SelectionHandle::SouthEast,
                                p,
                                Rect::new(
                                    0.,
                                    0.,
                                    this.display.image.width() as f32,
                                    this.display.image.height() as f32,
                                ),
                            ));
                            this.apply_resized_selection(w, cx);
                            cx.stop_propagation();
                        }
                    }
                    return;
                }
                if this.rate_focused(w, cx)
                    || e.keystroke.modifiers.control
                    || e.keystroke.modifiers.platform
                    || e.keystroke.modifiers.alt
                {
                    return;
                }
                match e.keystroke.key.as_str() {
                    "enter" if !e.is_held => this.finish(w, cx),
                    "1" if !e.is_held
                        && this.mode != CaptureMode::Screenshot
                        && this.selection.is_some() =>
                    {
                        this.finish(w, cx)
                    }
                    "s" | "g" | "l" if this.selection.is_some() => {
                        let mode = match e.keystroke.key.as_str() {
                            "g" => CaptureMode::Gif,
                            "l" => CaptureMode::Long,
                            _ => CaptureMode::Screenshot,
                        };
                        this.change_mode(mode, w, cx);
                    }
                    "c" => {
                        let x = (this.hover.x.max(0.) as u32).min(this.display.image.width() - 1);
                        let y = (this.hover.y.max(0.) as u32).min(this.display.image.height() - 1);
                        let p = this.display.image.get_pixel(x, y);
                        let _ = snip_platform::write_text(format!(
                            "#{:02X}{:02X}{:02X}",
                            p[0], p[1], p[2]
                        ));
                    }
                    "a" => this.select_all(cx),
                    "left" | "right" | "up" | "down" => {
                        let Some(mut r) = this.selection.or_else(|| this.candidate()) else {
                            return;
                        };
                        let (dx, dy) = match e.keystroke.key.as_str() {
                            "left" => (-1., 0.),
                            "right" => (1., 0.),
                            "up" => (0., -1.),
                            _ => (0., 1.),
                        };
                        if e.keystroke.modifiers.shift {
                            r.width = (r.width + dx).max(1.);
                            r.height = (r.height + dy).max(1.);
                        } else {
                            r.x = (r.x + dx)
                                .clamp(0., (this.display.image.width() as f32 - r.width).max(0.));
                            r.y = (r.y + dy)
                                .clamp(0., (this.display.image.height() as f32 - r.height).max(0.));
                        }
                        this.selection = Some(r.intersect(Rect::new(
                            0.,
                            0.,
                            this.display.image.width() as f32,
                            this.display.image.height() as f32,
                        )));
                        cx.notify();
                    }
                    _ => {}
                }
            }));
        if !self.active {
            return root;
        }
        if region.is_some() {
            root = root.child(
                design::image_label()
                    .absolute()
                    .left(px(ui.x.clamp(0., (f32::from(s.width) - 104.).max(0.))))
                    .top(px((ui.y - 24.).max(0.)))
                    .px_2()
                    .py(px(2.))
                    .child(guide),
            );
        }
        if self.selection.is_some()
            && self.anchor.is_none()
            && !self.editing()
            && self.resizing.is_none()
        {
            let setup = self.mode != CaptureMode::Screenshot;
            let gif = self.mode == CaptureMode::Gif;
            let width = if setup { 306. } else { 220. };
            let toolbar = snip_core::geometry::place_toolbar(
                ui,
                Rect::new(0., 0., f32::from(s.width), f32::from(s.height)),
                width,
                if f32::from(s.width) < width + 16. {
                    76.
                } else {
                    40.
                },
            );
            let mut controls = div()
                .h_flex()
                .items_center()
                .justify_end()
                .flex_wrap()
                .gap(design::spacing(cx, 4., 2.))
                .child(mode_buttons(self.mode, false, cx, Self::change_mode))
                .child(design::divider(cx));
            if setup {
                let input = self.rate_input(window, cx);
                let label = if gif {
                    "录制帧率 (1–30 FPS)"
                } else {
                    "采集间隔 (100–5000 ms)"
                };
                controls = controls
                    .child(design::tipped(
                        "rate-tip",
                        label,
                        div()
                            .w(px(58.))
                            .child(Input::new(&input).small().aria_label(label)),
                    ))
                    .child(design::detail(cx).child(if gif { "FPS" } else { "ms" }));
            }
            let tip = match self.mode {
                CaptureMode::Gif => "开始录制 (1 / Enter)",
                CaptureMode::Long => "开始长截图 (1 / Enter)",
                CaptureMode::Screenshot => "编辑选区 (Enter)",
            };
            controls = controls
                .child(design::tipped(
                    "full-tip",
                    "选择当前屏幕 (A)",
                    Button::new("full")
                        .with_size(px(28.))
                        .ghost()
                        .icon(design::glyph("monitor", 16.))
                        .accessibility_label("选择当前屏幕")
                        .on_click(cx.listener(|v, _, _, cx| v.select_all(cx))),
                ))
                .child(design::tipped(
                    "start-tip",
                    tip,
                    Button::new("confirm")
                        .with_size(px(28.))
                        .primary()
                        .accessibility_label(tip)
                        .child(crate::task_toolbar::action_icon(
                            if setup { "play" } else { "pencil" },
                            if setup { "1" } else { "" },
                        ))
                        .on_click(cx.listener(|v, _, w, cx| v.finish(w, cx))),
                ))
                .child(design::tipped(
                    "cancel-tip",
                    "取消截图 (Esc)",
                    Button::new("cancel")
                        .with_size(px(28.))
                        .ghost()
                        .icon(design::glyph("x", 16.))
                        .accessibility_label("取消截图")
                        .on_click(|_, _, cx| app::close_overlays(cx)),
                ));
            root = root.child(
                design::panel(cx)
                    .absolute()
                    .left(px(toolbar.x))
                    .top(px(toolbar.y))
                    .w(px(toolbar.width))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .p_1()
                    .child(controls),
            );
        }
        if self.editing() || self.resizing.is_some() {
            if self.resizing.is_none()
                && let Some(editor) = &self.editor
            {
                root = root.child(
                    div()
                        .absolute()
                        .left(px(ui.x))
                        .top(px(ui.y))
                        .w(px(ui.width))
                        .h(px(ui.height))
                        .child(editor.clone()),
                );
            }
            return root.children(self.resize_handles(ui, cx));
        }
        if self.selection.is_some() && self.anchor.is_none() {
            return root.children(self.resize_handles(ui, cx));
        }
        if self.anchor.is_none() && f32::from(s.width) >= 340. {
            root = root.child(
                div()
                    .absolute()
                    .top_4()
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(
                        design::image_label()
                            .px_3()
                            .py_1()
                            .child("拖动框选 / 单击选窗 / Esc 取消"),
                    ),
            );
        }
        let x = (self.hover.x.max(0.) as u32).min(self.display.image.width() - 1);
        let y = (self.hover.y.max(0.) as u32).min(self.display.image.height() - 1);
        let crop = image::imageops::crop_imm(
            &*self.display.image,
            x.saturating_sub(6),
            y.saturating_sub(6),
            13.min(self.display.image.width() - x.saturating_sub(6)),
            13.min(self.display.image.height() - y.saturating_sub(6)),
        )
        .to_image();
        let zoom = image::imageops::resize(&crop, 104, 104, image::imageops::FilterType::Nearest);
        let beside = |cursor: f32, viewport: f32, extent: f32| {
            if cursor + 24. + extent <= viewport - 8. {
                cursor + 24.
            } else {
                (cursor - extent - 16.).max(8.)
            }
        };
        let left = beside(self.hover.x * sx, f32::from(s.width), 120.);
        let top = beside(self.hover.y * sy, f32::from(s.height), 150.);
        root.child(
            design::image_label()
                .absolute()
                .left(px(left))
                .top(px(top))
                .v_flex()
                .items_center()
                .p_1()
                .child(img(app::texture(&zoom)).w(px(104.)).h(px(104.)))
                .child(format!("#{:02X}{:02X}{:02X}", color[0], color[1], color[2]))
                .child(
                    div()
                        .text_size(px(10.))
                        .child(format!("RGB {}, {}, {}", color[0], color[1], color[2])),
                )
                .child(div().text_size(px(10.)).child("C 复制色值")),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{CaptureMode, Overlay};
    use gpui_kit::{
        AppContext, Bounds, MouseButton, TestAppContext, VisualTestContext, WindowBounds,
        WindowOptions, point, px, size,
    };
    use snip_core::geometry::{DisplayMap, Rect};
    fn fixture(
        cx: &mut TestAppContext,
        windows: Vec<Rect>,
    ) -> (gpui_kit::AnyWindowHandle, gpui_kit::Entity<Overlay>) {
        cx.update(gpui_kit::init);
        let _rx = cx.update(crate::app::init_test_runtime);
        cx.update(|cx| {
            let display = snip_platform::CapturedDisplay {
                id: 9001,
                map: DisplayMap {
                    desktop: Rect::new(-200., -20., 200., 150.),
                    pixel_width: 400,
                    pixel_height: 300,
                },
                image: std::sync::Arc::new(image::RgbaImage::new(400, 300)),
                windows,
            };
            Overlay::open_prepared(
                display.clone(),
                crate::app::texture(&display.image),
                CaptureMode::Screenshot,
                snip_core::geometry::Point::new(-100., 40.),
                true,
                cx,
            )
            .unwrap()
        })
    }
    #[gpui_kit::test]
    fn initial_candidate_uses_pointer_before_any_mouse_move(cx: &mut TestAppContext) {
        let (_, view) = fixture(cx, vec![Rect::new(-150., 0., 100., 80.)]);
        cx.update(|cx| {
            let v = view.read(cx);
            assert_eq!(v.hover, snip_core::geometry::Point::new(200., 120.));
            assert_eq!(v.candidate(), Some(Rect::new(100., 40., 200., 160.)));
            assert!(v.selection.is_none());
            assert!(v.editor.is_none());
        });
    }
    #[gpui_kit::test]
    fn empty_desktop_click_enter_and_arrows_do_not_select_full_screen(cx: &mut TestAppContext) {
        let (window, view) = fixture(cx, vec![]);
        let mut visual = VisualTestContext::from_window(window, cx);
        visual.update(|w, cx| {
            let _ = w.draw(cx);
        });
        cx.simulate_keystrokes(window, "enter left");
        visual.simulate_mouse_down(
            point(px(100.), px(60.)),
            MouseButton::Left,
            Default::default(),
        );
        visual.simulate_mouse_up(
            point(px(100.), px(60.)),
            MouseButton::Left,
            Default::default(),
        );
        cx.update(|cx| {
            assert!(view.read(cx).candidate().is_none());
            assert!(view.read(cx).selection.is_none());
            assert!(view.read(cx).editor.is_none());
        });
        cx.simulate_keystrokes(window, "a enter");
        cx.update(|cx| {
            let v = view.read(cx);
            assert_eq!(v.selection, Some(Rect::new(0., 0., 400., 300.)));
            assert_eq!(
                v.editor
                    .as_ref()
                    .unwrap()
                    .read(cx)
                    .doc
                    .original
                    .dimensions(),
                (400, 300)
            );
        });
    }
    #[gpui_kit::test]
    fn empty_desktop_manual_drag_enters_one_editor(cx: &mut TestAppContext) {
        let (window, view) = fixture(cx, vec![]);
        let mut visual = VisualTestContext::from_window(window, cx);
        visual.update(|w, cx| {
            let _ = w.draw(cx);
        });
        visual.simulate_mouse_down(
            point(px(20.), px(30.)),
            MouseButton::Left,
            Default::default(),
        );
        visual.simulate_mouse_move(
            point(px(80.), px(90.)),
            Some(MouseButton::Left),
            Default::default(),
        );
        visual.simulate_mouse_up(
            point(px(80.), px(90.)),
            MouseButton::Left,
            Default::default(),
        );
        cx.update(|cx| {
            let v = view.read(cx);
            assert_eq!(v.selection, Some(Rect::new(40., 60., 120., 120.)));
            assert_eq!(
                v.editor
                    .as_ref()
                    .unwrap()
                    .read(cx)
                    .doc
                    .original
                    .dimensions(),
                (120, 120)
            );
        });
    }
    #[gpui_kit::test]
    fn switch_modes_preserves_selection_until_explicit_start(cx: &mut TestAppContext) {
        let (window, view) = fixture(cx, vec![]);
        let rx = cx.update(crate::app::init_test_runtime);
        let mut visual = VisualTestContext::from_window(window, cx);
        let initial = Rect::new(20., 30., 260., 190.);
        let editor = visual.update(|w, cx| {
            view.update(cx, |v, cx| v.restore_selection(initial, w, cx));
            let _ = w.draw(cx);
            view.read(cx).editor.clone().unwrap()
        });
        cx.simulate_keystrokes(window, "g");
        visual.update(|w, cx| {
            let _ = w.draw(cx);
            let v = view.read(cx);
            assert_eq!(v.mode, CaptureMode::Gif);
            assert!(!v.editing());
            assert_eq!(v.selection, Some(initial));
            assert!(
                cx.try_global::<crate::editor::ActiveCaptureEditor>()
                    .is_none()
            );
            v.rates[0]
                .clone()
                .unwrap()
                .update(cx, |i, cx| i.set_value("25", w, cx));
        });
        cx.simulate_keystrokes(window, "shift-right l shift-down");
        visual.update(|w, cx| {
            let _ = w.draw(cx);
            let v = view.read(cx);
            assert_eq!(v.mode, CaptureMode::Long);
            assert_eq!(v.selection, Some(Rect::new(20., 30., 261., 191.)));
            assert_eq!(
                v.rates[1].as_ref().unwrap().read(cx).value().as_str(),
                "450"
            );
            assert!(rx.try_recv().is_err());
        });
        cx.simulate_keystrokes(window, "s");
        visual.update(|w, cx| {
            let _ = w.draw(cx);
            let v = view.read(cx);
            assert!(v.editing());
            assert_eq!(v.editor.as_ref(), Some(&editor));
            assert_eq!(editor.read(cx).doc.original.dimensions(), (261, 191));
        });
        cx.simulate_keystrokes(window, "g 1");
        let Ok(crate::app::Event::StartTask(_, rect, true, 25)) = rx.try_recv() else {
            panic!("expected an explicit GIF start using the previously entered FPS")
        };
        assert_eq!(rect, Rect::new(20., 30., 261., 191.));
        assert!(rx.try_recv().is_err());
        cx.simulate_keystrokes(window, "l");
        visual.update(|w, cx| {
            let _ = w.draw(cx);
            let input = view.read(cx).rates[1].clone().unwrap();
            input.update(cx, |v, cx| v.focus(w, cx));
            let _ = w.draw(cx);
        });
        cx.simulate_keystrokes(window, "enter");
        assert!(
            matches!(rx.try_recv(),Ok(crate::app::Event::StartTask(_,r,false,450)) if r == rect)
        );
    }
    #[gpui_kit::test]
    fn selected_capture_resizes_through_real_handle_events(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (window, view) = cx.update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(800.), px(600.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |w, cx| {
                    let image = std::sync::Arc::new(image::RgbaImage::new(1600, 1200));
                    let view = cx.new(|cx| Overlay {
                        active: true,
                        display: snip_platform::CapturedDisplay {
                            id: 0,
                            map: DisplayMap {
                                desktop: Rect::new(0., 0., 800., 600.),
                                pixel_width: 1600,
                                pixel_height: 1200,
                            },
                            image: image.clone(),
                            windows: vec![],
                        },
                        texture: crate::app::texture(&image),
                        mode: CaptureMode::Screenshot,
                        rates: Default::default(),
                        anchor: None,
                        moving: None,
                        selection: Some(Rect::new(100., 100., 400., 300.)),
                        hover: Default::default(),
                        focus: cx.focus_handle(),
                        editor: None,
                        resizing: None,
                        editing_rect: None,
                    });
                    view.update(cx, |v, cx| v.begin_edit(w, cx));
                    view
                },
            )
            .unwrap()
        });
        let mut visual = VisualTestContext::from_window(window, cx);
        visual.update(|w, cx| {
            let _ = w.draw(cx);
        });
        visual.simulate_mouse_down(
            point(px(250.), px(200.)),
            MouseButton::Left,
            Default::default(),
        );
        cx.update(|cx| {
            assert!(
                view.read(cx).resizing.is_some(),
                "bottom-right handle must win over annotation canvas"
            )
        });
        visual.update(|w, cx| {
            let _ = w.draw(cx);
        });
        visual.simulate_mouse_move(
            point(px(300.), px(250.)),
            Some(MouseButton::Left),
            Default::default(),
        );
        visual.simulate_mouse_up(
            point(px(300.), px(250.)),
            MouseButton::Left,
            Default::default(),
        );
        cx.update(|cx| {
            let v = view.read(cx);
            assert!(v.resizing.is_none());
            assert_eq!(v.selection, Some(Rect::new(100., 100., 500., 400.)));
            assert_eq!(
                v.editor
                    .as_ref()
                    .unwrap()
                    .read(cx)
                    .doc
                    .original
                    .dimensions(),
                (500, 400)
            );
        });
        visual.update(|w, cx| {
            let _ = w.draw(cx);
            w.simulate_next_frame(cx);
            let _ = w.draw(cx);
        });
        cx.simulate_keystrokes(window, "shift-right");
        cx.update(|cx| {
            assert_eq!(
                view.read(cx)
                    .editor
                    .as_ref()
                    .unwrap()
                    .read(cx)
                    .doc
                    .original
                    .dimensions(),
                (501, 400)
            )
        });
        for (key, from, to, expected) in [
            (
                "g",
                (300.5, 250.),
                (340., 280.),
                Rect::new(100., 100., 580., 460.),
            ),
            (
                "l",
                (340., 280.),
                (260., 220.),
                Rect::new(100., 100., 420., 340.),
            ),
        ] {
            cx.simulate_keystrokes(window, key);
            visual.update(|w, cx| {
                let _ = w.draw(cx);
            });
            visual.simulate_mouse_down(
                point(px(from.0), px(from.1)),
                MouseButton::Left,
                Default::default(),
            );
            visual.update(|w, cx| {
                let _ = w.draw(cx);
            });
            visual.simulate_mouse_move(
                point(px(to.0), px(to.1)),
                Some(MouseButton::Left),
                Default::default(),
            );
            visual.simulate_mouse_up(
                point(px(to.0), px(to.1)),
                MouseButton::Left,
                Default::default(),
            );
            cx.update(|cx| {
                assert!(!view.read(cx).editing());
                assert_eq!(view.read(cx).selection, Some(expected));
            });
        }
    }
}
