//! Opt-in clipboard picker. Only explicitly pinned entries survive the session.
use crate::{
    app::{self, Runtime},
    ui,
    ui::{glyph, tipped},
};
use chrono::Utc;
use gpui_kit::{
    component::{
        button::*,
        input::{Input, InputEvent, InputState},
        *,
    },
    prelude::*,
    *,
};
use snip_core::{
    clip_history::{Content, Edit, Entry, Shelf},
    config::Config,
};
use snip_platform::{
    ClipboardProvider, NativeClipboard,
    quick_clip::{self as native, PasteTarget},
};
use std::{collections::HashMap, sync::Arc, time::Duration};

#[derive(Default)]
struct Session {
    shelf: Shelf,
    picker: Option<AnyWindowHandle>,
    view: Option<WeakEntity<Picker>>,
    opening: Option<Task<()>>,
    edits: Option<async_channel::Sender<Option<Edit>>>,
    _task: Option<Task<()>>,
    error: Option<String>,
}
impl Global for Session {}

pub fn sync(cx: &mut App) {
    if let Some(handle) = cx.try_global::<Session>().and_then(|s| s.picker) {
        let _ = handle.update(cx, |_, w, _| w.remove_window());
    }
    cx.set_global(Session::default());
    if !cx.global::<Runtime>().config.quick_clip.enabled {
        return;
    }
    let (tx, rx) = async_channel::bounded(16);
    let path = Config::path().with_file_name("favorites.v1");
    let task = cx.spawn(async move |cx| {
        // Take a baseline before loading favorites, so enabling never imports old clipboard data.
        let mut seen = native::sequence();
        let mut shelf = match smol::unblock({
            let path = path.clone();
            move || Shelf::load(&path)
        })
        .await
        {
            Ok(data) => data,
            Err(_) => {
                cx.update(|cx| {
                    cx.global_mut::<Session>().error =
                        Some("常用内容文件无法读取，已保留原文件，收藏暂不可用".into())
                });
                Shelf::default()
            }
        };
        cx.update(|cx| cx.global_mut::<Session>().shelf = shelf.clone());
        let mut failures = 0;
        let mut checked = std::time::Instant::now();
        loop {
            let request = smol::future::or(async { rx.recv().await.ok() }, async {
                smol::Timer::after(Duration::from_millis(220)).await;
                None
            })
            .await;
            let version = native::sequence();
            if request.is_none() && version == seen && checked.elapsed() < Duration::from_secs(60) {
                continue;
            }
            checked = std::time::Instant::now();
            let edit = request.flatten();
            let file = path.clone();
            let config = cx.update(|cx| cx.global::<Runtime>().config.quick_clip.clone());
            let (updated, result) = smol::unblock(move || {
                let now = Utc::now();
                let result = if let Some(edit) = edit {
                    shelf.edit(edit, &file).map(|_| true)
                } else if version == seen {
                    Ok(shelf.prune(&config, now))
                } else {
                    native::snapshot(version).map(|content| match content {
                        Some(item) => shelf.record(item, &config, now),
                        None => shelf.prune(&config, now),
                    })
                };
                (shelf, result)
            })
            .await;
            shelf = updated;
            if edit.is_none() {
                if result.is_err() && failures < 3 {
                    failures += 1;
                    continue;
                }
                seen = version;
                failures = 0;
            }
            match result {
                Ok(true) => cx.update(|cx| cx.global_mut::<Session>().shelf = shelf.clone()),
                Err(e) if edit.is_some() => cx.update(|cx| {
                    if let Some(h) = cx.global::<Session>().picker {
                        let _ = h.update(cx, |_, w, cx| {
                            ui::notify(w, format!("保存常用内容失败：{e}"), true, cx)
                        });
                    }
                }),
                _ => {}
            }
        }
    });
    let session = cx.global_mut::<Session>();
    session.edits = Some(tx);
    session._task = Some(task);
}

fn edit(edit: Edit, w: &mut Window, cx: &mut App) -> bool {
    let Some(session) = cx.try_global::<Session>() else {
        return false;
    };
    if !matches!(edit, Edit::Clear | Edit::Delete(_))
        && let Some(error) = &session.error
    {
        ui::notify(w, error.clone(), true, cx);
        return false;
    }
    if session
        .edits
        .as_ref()
        .is_some_and(|tx| tx.try_send(Some(edit)).is_ok())
    {
        true
    } else {
        ui::notify(w, "剪贴板忙，请重试", true, cx);
        false
    }
}
pub fn clear(w: &mut Window, cx: &mut App) {
    if edit(Edit::Clear, w, cx) {
        ui::notify(w, "已清空历史，常用内容已保留", false, cx);
    }
}

#[cfg(debug_assertions)]
pub fn fixture(image: image::RgbaImage, cx: &mut App) {
    let mut shelf = Shelf::default();
    for item in [
        "deskfacet · 快捷剪贴板",
        "cargo test --locked --workspace",
        "周五 14:00  交互方案评审",
        "今天的设计稿已更新，请检查标注工具栏与快捷剪贴板的浅色和深色主题。",
    ] {
        shelf.record(
            Content::Text(item.into()),
            &Default::default(),
            chrono::Utc::now(),
        );
    }
    shelf.record(
        Content::Image(image),
        &Default::default(),
        chrono::Utc::now(),
    );
    shelf.record(
        Content::Text("会议记录 · 产品体验".into()),
        &Default::default(),
        chrono::Utc::now(),
    );
    let pinned = shelf.history().nth(2).unwrap().clone();
    shelf.favorites.push(pinned);
    cx.set_global(Session {
        shelf,
        ..Session::default()
    });
    cx.global_mut::<Runtime>().config.quick_clip.enabled = true;
    open(cx);
}

pub fn refresh(cx: &App) {
    if let Some(tx) = cx.try_global::<Session>().and_then(|s| s.edits.as_ref()) {
        let _ = tx.try_send(None);
    }
}

pub fn open(cx: &mut App) {
    if !cx.global::<Runtime>().config.quick_clip.enabled {
        crate::updates::open_section(12, cx);
        return;
    }
    if cx.try_global::<Session>().is_none() {
        return;
    }
    if let Some(h) = cx.global::<Session>().picker
        && h.update(cx, |_, w, _| w.remove_window()).is_ok()
    {
        return;
    }
    // A copy immediately followed by the shortcut must not wait for the next poll.
    refresh(cx);
    let target = if crate::is_docs_demo() {
        None
    } else {
        PasteTarget::capture()
    };
    if crate::is_docs_demo() {
        show(target, None, cx);
        return;
    }
    if cx.global_mut::<Session>().opening.take().is_some() {
        return;
    }
    // Never block the UI or focus the search field while AX/UIA queries the original app.
    let task = cx.spawn(async move |cx| {
        let caret = smol::future::or(smol::unblock(native::caret), async {
            smol::Timer::after(Duration::from_millis(180)).await;
            None
        })
        .await;
        cx.update(|cx| {
            cx.global_mut::<Session>().opening = None;
            if PasteTarget::capture() == target {
                show(target, caret, cx);
            }
        });
    });
    cx.global_mut::<Session>().opening = Some(task);
}

type Anchor = (snip_core::geometry::Point, f32);

fn show(target: Option<PasteTarget>, caret: Option<Anchor>, cx: &mut App) {
    let anchor = caret.and_then(|c| locate(c, cx)).or_else(|| {
        let p = snip_platform::cursor_position().ok()?;
        locate((p, p.y), cx)
    });
    cx.activate(true);
    match build(target, anchor, cx) {
        Ok((handle, view)) => {
            let session = cx.global_mut::<Session>();
            session.picker = Some(handle);
            session.view = Some(view.downgrade());
            let _ = handle.update(cx, |_, w, _| w.activate_window());
        }
        Err(e) => app::status(cx, format!("打开快捷剪贴板失败：{e}")),
    }
}

pub fn pin_selected(cx: &mut App) -> bool {
    let Some((handle, picker)) = cx
        .try_global::<Session>()
        .and_then(|s| Some((s.picker?, s.view.as_ref()?.upgrade()?)))
    else {
        return false;
    };
    handle
        .update(cx, |_, w, cx| {
            if !w.is_window_active() {
                return false;
            }
            picker.update(cx, |v, cx| v.pin(w, cx));
            true
        })
        .unwrap_or(false)
}

type Placement = (Bounds<Pixels>, DisplayId);

fn locate((bottom, top): Anchor, cx: &App) -> Option<Placement> {
    let mut at = bottom;
    if top < bottom.y {
        at.y -= 0.5;
    }
    let (id, desktop) = snip_platform::desktop_display_at(at)?;
    let display = cx
        .displays()
        .into_iter()
        .find(|d| u64::from(d.id()) == id)?;
    let logical = display.bounds();
    // macOS display origins are local in GPUI. Win32 coordinates are physical,
    // and the target display's scale may differ from the primary display.
    let x = logical.left() + logical.size.width * ((bottom.x - desktop.x) / desktop.width);
    let y = |v| logical.top() + logical.size.height * ((v - desktop.y) / desktop.height);
    let requested = cx.global::<Runtime>().config.quick_clip.window_size;
    Some((
        place(
            display.visible_bounds(),
            point(x, y(bottom.y)),
            y(top),
            requested,
        ),
        display.id(),
    ))
}

fn place(
    work: Bounds<Pixels>,
    anchor: Point<Pixels>,
    top: Pixels,
    [width, height]: [u32; 2],
) -> Bounds<Pixels> {
    let width = px(width.max(350) as f32).min(work.size.width);
    let height = px(height.max(240) as f32).min(work.size.height);
    let below = anchor.y + px(7.);
    let above = top - px(7.) - height;
    let y = if below + height <= work.bottom()
        || (above < work.top() && work.bottom() - below >= top - work.top())
    {
        below
    } else {
        above
    };
    Bounds::new(
        point(
            anchor.x.clamp(work.left(), work.right() - width),
            y.clamp(work.top(), work.bottom() - height),
        ),
        size(width, height),
    )
}

fn build(
    target: Option<PasteTarget>,
    placement: Option<Placement>,
    cx: &mut App,
) -> anyhow::Result<(AnyWindowHandle, Entity<Picker>)> {
    let [width, height] = cx.global::<Runtime>().config.quick_clip.window_size;
    let bounds = placement.map(|p| p.0).unwrap_or_else(|| {
        let work = cx
            .primary_display()
            .map(|d| d.visible_bounds())
            .unwrap_or_default();
        Bounds::centered(
            None,
            size(
                px(width.max(350) as f32).min(work.size.width),
                px(height.max(240) as f32).min(work.size.height),
            ),
            cx,
        )
    });
    gpui_kit::open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id: placement.map(|p| p.1),
            window_min_size: Some(size(
                px(350.).min(bounds.size.width),
                px(240.).min(bounds.size.height),
            )),
            titlebar: None,
            // Windows popups omit WS_THICKFRAME, which prevents resizing by the sides.
            is_resizable: true,
            is_minimizable: false,
            ..Default::default()
        },
        cx,
        |w, cx| {
            ui::watch_appearance(w);
            #[cfg(target_os = "macos")]
            app::prepare_window(w);
            #[cfg(target_os = "windows")]
            app::apply_style(w, snip_platform::WindowStyle::default());
            let search = cx.new(|cx| InputState::new(w, cx).placeholder("搜索文字或图片尺寸"));
            search.update(cx, |s, cx| s.focus(w, cx));
            cx.new(|cx| Picker::new(search, target, w, cx))
        },
    )
}

struct Picker {
    search: Entity<InputState>,
    target: Option<PasteTarget>,
    starred: bool,
    selected: Option<u64>,
    rows: Vec<Arc<Entry>>,
    thumbnails: HashMap<u64, Arc<RenderImage>>,
    scroll: UniformListScrollHandle,
    busy: bool,
    initial_size: gpui_kit::Size<Pixels>,
    hover: Option<u64>,
    hover_task: Option<Task<()>>,
    popup: Option<AnyWindowHandle>,
    inline: Option<AnyView>,
    resized: Option<[u32; 2]>,
}
impl Picker {
    fn new(
        search: Entity<InputState>,
        target: Option<PasteTarget>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.subscribe(&search, |v, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                v.refresh(true, cx);
            }
        })
        .detach();
        cx.observe_global::<Session>(|v, cx| v.refresh(false, cx))
            .detach();
        cx.observe_window_activation(w, |v, w, cx| {
            if !w.is_window_active() && !v.busy {
                w.remove_window();
                cx.notify();
            }
        })
        .detach();
        cx.observe_window_bounds(w, |v, w, cx| {
            v.dismiss(cx);
            let current = w.viewport_size();
            if current.width >= px(350.) && current.height >= px(240.) {
                v.resized = (current != v.initial_size).then_some([
                    f32::from(current.width).round() as u32,
                    f32::from(current.height).round() as u32,
                ]);
            }
        })
        .detach();
        cx.on_release(|v: &mut Self, cx| {
            v.dismiss(cx);
            if let Some(size) = v.resized
                && !crate::is_docs_demo()
            {
                let config = &mut cx.global_mut::<Runtime>().config;
                config.quick_clip.window_size = size;
                if !cfg!(test)
                    && let Err(e) = config.save(&Config::path())
                {
                    tracing::warn!("保存剪贴板窗口尺寸失败：{e}");
                }
            }
            for (_, img) in v.thumbnails.drain() {
                cx.drop_image(img, None);
            }
        })
        .detach();
        let mut view = Self {
            search,
            target,
            starred: false,
            selected: None,
            rows: Vec::new(),
            thumbnails: HashMap::new(),
            scroll: UniformListScrollHandle::new(),
            busy: false,
            initial_size: w.viewport_size(),
            hover: None,
            hover_task: None,
            popup: None,
            inline: None,
            resized: None,
        };
        view.refresh(true, cx);
        view
    }
    fn refresh(&mut self, reset: bool, cx: &mut Context<Self>) {
        self.dismiss(cx);
        let shelf = &cx.global::<Session>().shelf;
        let list: Box<dyn Iterator<Item = &Arc<Entry>>> = if self.starred {
            Box::new(shelf.favorites.iter())
        } else {
            Box::new(shelf.history())
        };
        let query = self.search.read(cx).value().trim().to_lowercase();
        let follow_latest = !self.starred && self.selected == self.rows.first().map(|row| row.id);
        self.rows = list
            .filter(|entry| entry.matches(&query))
            .cloned()
            .collect();
        if reset || follow_latest || !self.rows.iter().any(|e| Some(e.id) == self.selected) {
            self.selected = self.rows.first().map(|e| e.id);
            self.scroll.scroll_to_item_strict(0, ScrollStrategy::Top);
        }
        let images: std::collections::HashSet<_> = self
            .rows
            .iter()
            .filter(|entry| entry.thumbnail.is_some())
            .map(|entry| entry.id)
            .collect();
        for (_, image) in self.thumbnails.extract_if(|id, _| !images.contains(id)) {
            cx.defer(move |cx| cx.drop_image(image, None));
        }
        cx.notify();
    }
    fn pin(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy || crate::is_docs_demo() {
            return;
        }
        let Some(entry) = self
            .rows
            .iter()
            .find(|e| Some(e.id) == self.selected)
            .cloned()
        else {
            return;
        };
        self.busy = true;
        let handle = w.window_handle();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    native::pin_image(&entry.content).map(app::PreparedImage::from_clipboard)
                })
                .await;
            let _ = handle.update(cx, |_, w, cx| match result {
                Ok(image) => {
                    w.remove_window();
                    app::send(cx, app::Event::Pin(image, None));
                }
                Err(e) => {
                    let _ = this.update(cx, |v, cx| {
                        v.busy = false;
                        cx.notify();
                    });
                    ui::notify(w, format!("贴图失败：{e}"), true, cx);
                }
            });
        })
        .detach();
    }
    fn choose(&mut self, id: u64, accept: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy || crate::is_docs_demo() {
            return;
        }
        let Some(entry) = self.rows.iter().find(|e| e.id == id).cloned() else {
            return;
        };
        let auto = accept && cx.global::<Runtime>().config.quick_clip.auto_paste;
        let target = self.target.filter(|_| auto);
        self.busy = true;
        cx.notify();
        let handle = Window::window_handle(w);
        cx.spawn(async move |this, cx| {
            let result = smol::unblock(move || {
                match &entry.content {
                    Content::Image(image) => NativeClipboard.write_image(image),
                    Content::Text(text) => snip_platform::write_text(text.clone()),
                }
                .map(|_| native::sequence())
            })
            .await;
            let Ok(Some((target, version))) = handle.update(cx, |_, w, cx| {
                let _ = this.update(cx, |v, cx| {
                    v.busy = false;
                    cx.notify();
                });
                let Ok(version) = result else {
                    ui::notify(w, "写入剪贴板失败，请重试", true, cx);
                    return None;
                };
                if !accept {
                    ui::notify(w, "已复制", false, cx);
                    return None;
                }
                if !w.is_window_active() {
                    w.remove_window();
                    return None;
                }
                if let Some(t) = target {
                    if let Err(e) = t.restore() {
                        ui::notify(w, e.to_string(), true, cx);
                        return None;
                    }
                    w.remove_window();
                    Some((t, version))
                } else {
                    w.remove_window();
                    None
                }
            }) else {
                return;
            };
            cx.background_executor()
                .timer(Duration::from_millis(130))
                .await;
            if let Err(e) = target.paste(version) {
                cx.update(|cx| app::status(cx, e.to_string()));
            }
        })
        .detach();
    }
}

fn preview_size(
    (width, height): (u32, u32),
    available: gpui_kit::Size<Pixels>,
) -> gpui_kit::Size<Pixels> {
    let scale = (f32::from(available.width).min(420.) / width as f32)
        .min(f32::from(available.height).min(300.) / height as f32)
        .min(4.);
    size(px(width as f32 * scale), px(height as f32 * scale))
}

// Keep the entire preview outside the list and inside the monitor work area.
fn detail_bounds(
    list: Bounds<Pixels>,
    work: Bounds<Pixels>,
    y: Pixels,
    content: &Content,
) -> Option<Bounds<Pixels>> {
    let gap = px(6.);
    let right = work.right() - list.right() - gap;
    let left = list.left() - work.left() - gap;
    let below = work.bottom() - list.bottom() - gap;
    let above = list.top() - work.top() - gap;
    let side = right.max(left) >= px(210.);
    let width = if side {
        right.max(left)
    } else {
        work.size.width
    }
    .min(px(442.));
    let height = if side {
        work.size.height
    } else {
        above.max(below)
    }
    .min(px(350.));
    if width < px(160.) || height < px(100.) {
        return None;
    }
    let available = size(width - px(22.), height - px(50.));
    let content_size = match content {
        Content::Image(image) => preview_size(image.dimensions(), available),
        Content::Text(text) => {
            let columns = (f32::from(available.width) / 13.).max(1.) as usize;
            let lines = text
                .lines()
                .take(16)
                .map(|line| {
                    line.chars()
                        .take(columns * 16)
                        .count()
                        .max(1)
                        .div_ceil(columns)
                })
                .sum::<usize>();
            size(
                available.width,
                px(lines.max(1) as f32 * 19.).min(available.height),
            )
        }
    };
    let width = (content_size.width + px(22.)).max(px(160.)).min(width);
    let height = content_size.height + px(50.);
    let origin = if side {
        point(
            if right >= left {
                list.right() + gap
            } else {
                list.left() - gap - width
            },
            y - px(32.),
        )
    } else {
        point(
            list.left(),
            if below >= above {
                list.bottom() + gap
            } else {
                list.top() - gap - height
            },
        )
    };
    Some(Bounds::new(
        point(
            origin.x.clamp(work.left(), work.right() - width),
            origin.y.clamp(work.top(), work.bottom() - height),
        ),
        size(width, height),
    ))
}

struct Detail {
    text: Option<SharedString>,
    image: Option<Arc<RenderImage>>,
    label: String,
    bounds: gpui_kit::Size<Pixels>,
}
impl Detail {
    fn open(
        entry: Arc<Entry>,
        available: gpui_kit::Size<Pixels>,
        w: &Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let density = w.scale_factor();
        cx.new(|cx| {
            match &entry.content {
                Content::Text(text) => {
                    // Bound layout cost for clipboard payloads up to 1 MiB.
                    let end = text.char_indices().nth(8192).map_or(text.len(), |(i, _)| i);
                    let label = if end < text.len() {
                        "文本 · 仅预览前 8192 个字符".into()
                    } else {
                        format!("文本 · {} 个字符", text.chars().count())
                    };
                    Self {
                        text: Some(text[..end].to_owned().into()),
                        image: None,
                        label,
                        bounds: available,
                    }
                }
                Content::Image(image) => {
                    let bounds = preview_size(image.dimensions(), available);
                    let scale = density * f32::from(bounds.width) / image.width() as f32;
                    let label = entry.preview.clone();
                    cx.on_release(|v: &mut Self, cx| {
                        if let Some(texture) = v.image.take() {
                            cx.drop_image(texture, None);
                        }
                    })
                    .detach();
                    cx.spawn(async move |this, cx| {
                        let texture = smol::unblock(move || {
                            let Content::Image(image) = &entry.content else {
                                unreachable!()
                            };
                            app::texture_scaled(image, scale)
                        })
                        .await;
                        let _ = this.update(cx, |v, cx| {
                            v.image = Some(texture);
                            cx.notify();
                        });
                    })
                    .detach();
                    Self {
                        text: None,
                        image: None,
                        label,
                        bounds,
                    }
                }
            }
        })
    }
}
impl Render for Detail {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .v_flex()
            .gap(px(6.))
            .p(px(10.))
            .rounded_lg()
            .size_full()
            .overflow_hidden()
            .bg(cx.theme().background)
            .border_1()
            .border_color(cx.theme().border)
            .text_color(cx.theme().foreground)
            .text_size(px(ui::BODY))
            .line_height(px(19.))
            .child(ui::detail(cx).child(self.label.clone()))
            .child(if let Some(text) = &self.text {
                div()
                    .id("clip-text")
                    .debug_selector(|| "preview-text".to_string())
                    .w(self.bounds.width)
                    .max_h(self.bounds.height)
                    .overflow_y_scroll()
                    .whitespace_normal()
                    .child(text.clone())
                    .into_any_element()
            } else {
                div()
                    .w(self.bounds.width)
                    .h(self.bounds.height)
                    .mx_auto()
                    .bg(cx.theme().muted)
                    .when_some(self.image.clone(), |d, image| {
                        d.child(img(image).size_full().object_fit(ObjectFit::Contain))
                    })
                    .into_any_element()
            })
    }
}

fn preview_hovered(w: &Window) -> bool {
    #[cfg(target_os = "windows")]
    {
        w.is_window_hovered()
    }
    #[cfg(target_os = "macos")]
    {
        // GPUI treats only the key window as hovered on macOS. This popup
        // must not become key: the picker still owns the search field.
        app::raw(w)
            .and_then(snip_platform::inspect_window_rect)
            .is_ok_and(|rect| snip_platform::cursor_position().is_ok_and(|p| rect.contains(p)))
    }
}

struct Drag(u64);
impl Render for Drag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .bg(cx.theme().background)
            .border_1()
            .border_color(cx.theme().primary)
            .rounded_md()
            .px_3()
            .py_1()
            .child("移动常用条目")
    }
}
impl Picker {
    fn dismiss(&mut self, cx: &mut App) {
        self.hover_task = None;
        self.hover = None;
        self.inline = None;
        if let Some(window) = self.popup.take() {
            let _ = window.update(cx, |_, w, _| w.remove_window());
        }
    }

    fn hover_row(&mut self, id: u64, over: bool, w: &mut Window, cx: &mut Context<Self>) {
        if !over && self.hover != Some(id) {
            return;
        }
        self.hover = over.then_some(id);
        let handle = w.window_handle();
        self.hover_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(if over { 280 } else { 240 }))
                .await;
            loop {
                let keep = handle
                    .update(cx, |_, w, cx| {
                        this.update(cx, |v, cx| {
                            if !over
                                && v.inline.is_some()
                                && w.mouse_position().y >= w.viewport_size().height - px(148.)
                            {
                                return false;
                            }
                            if !over
                                && v.popup.is_some_and(|h| {
                                    h.update(cx, |_, w, _| preview_hovered(w)).unwrap_or(false)
                                })
                            {
                                return true;
                            }
                            if let Some(h) = v.popup.take() {
                                let _ = h.update(cx, |_, w, _| w.remove_window());
                            }
                            v.inline = None;
                            if over && let Some(entry) = v.rows.iter().find(|e| e.id == id).cloned()
                            {
                                v.preview(entry, w, cx);
                            }
                            cx.notify();
                            false
                        })
                        .unwrap_or(false)
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(180))
                    .await;
            }
        }));
    }

    fn preview(&mut self, entry: Arc<Entry>, w: &Window, cx: &mut Context<Self>) {
        let area = w.display(cx).and_then(|display| {
            let row_y = w.bounds().top() + w.mouse_position().y;
            detail_bounds(w.bounds(), display.visible_bounds(), row_y, &entry.content)
                .map(|bounds| (bounds, display.id()))
        });
        if let Some((bounds, display)) = area {
            let item = entry.clone();
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                display_id: Some(display),
                kind: WindowKind::PopUp,
                titlebar: None,
                focus: false,
                is_resizable: false,
                is_movable: false,
                is_minimizable: false,
                window_background: WindowBackgroundAppearance::Transparent,
                ..Default::default()
            };
            match cx.open_window(options, |w, cx| {
                app::apply_style(
                    w,
                    snip_platform::WindowStyle {
                        no_activate: true,
                        ..Default::default()
                    },
                );
                Detail::open(
                    item,
                    size(bounds.size.width - px(22.), bounds.size.height - px(50.)),
                    w,
                    cx,
                )
            }) {
                Ok(window) => {
                    self.popup = Some(window.into());
                    return;
                }
                Err(e) => tracing::warn!("预览窗口不可用：{e}"),
            }
        }
        // No free edge on a small work area: reserve space instead of covering rows.
        self.inline = Some(
            Detail::open(
                entry,
                size(w.viewport_size().width - px(22.), px(60.)),
                w,
                cx,
            )
            .into(),
        );
    }
    fn key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if key.modifiers.alt || key.modifiers.platform || key.modifiers.shift {
            return;
        }
        if matches!(key.key.as_str(), "enter" | "tab")
            && !self.search.read(cx).focus_handle(cx).is_focused(w)
        {
            return;
        }
        let len = self.rows.len();
        match key.key.as_str() {
            "escape" => w.remove_window(),
            "f3" if !event.is_held && !key.modifiers.control => self.pin(w, cx),
            "tab" => {
                self.starred = !self.starred;
                self.refresh(true, cx);
            }
            "up" | "down" if len > 0 => {
                self.dismiss(cx);
                let index = self
                    .rows
                    .iter()
                    .position(|item| Some(item.id) == self.selected)
                    .unwrap_or_default();
                let index = if key.key == "down" {
                    (index + 1) % len
                } else {
                    (index + len - 1) % len
                };
                self.selected = Some(self.rows[index].id);
                self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
                cx.notify();
            }
            "enter" if !event.is_held => {
                if let Some(id) = self.selected {
                    self.choose(id, true, w, cx);
                }
            }
            digit
                if key.modifiers.control
                    && !event.is_held
                    && matches!(digit.as_bytes(), [b'1'..=b'9']) =>
            {
                let index = usize::from(digit.as_bytes()[0] - b'1');
                if let Some(entry) = self.rows.get(index) {
                    self.choose(entry.id, true, w, cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
        w.prevent_default();
    }
    fn row(&mut self, index: usize, cx: &Context<Self>) -> impl IntoElement + use<> {
        let entry = &self.rows[index];
        let id = entry.id;
        let selected = self.selected == Some(id);
        let starred = cx
            .global::<Session>()
            .shelf
            .favorites
            .iter()
            .any(|e| e.id == id);
        let hover = cx.theme().muted;
        let tint = cx.theme().primary;
        let thumb = entry.thumbnail.as_ref().map(|thumb| {
            self.thumbnails
                .entry(id)
                .or_insert_with(|| app::texture(thumb))
                .clone()
        });

        let mut row = div()
            .id(("clip", id))
            .on_hover(cx.listener(move |v, over: &bool, w, cx| v.hover_row(id, *over, w, cx)))
            .w_full()
            .min_w_0()
            .h_flex()
            .items_center()
            .h(px(44.))
            .gap_1()
            .px_1()
            .rounded_md()
            .when(selected, |d| d.bg(cx.theme().primary.opacity(0.12)))
            .when(!selected, |d| d.hover(move |s| s.bg(hover)))
            .when(self.starred, |d| {
                d.drag_over::<Drag>(move |s, _, _, _| s.bg(tint.opacity(0.2)))
                    .on_drop(move |drag: &Drag, w, cx| {
                        if drag.0 != id {
                            edit(
                                Edit::Move {
                                    from: drag.0,
                                    to: id,
                                },
                                w,
                                cx,
                            );
                        }
                    })
                    .child(tipped(
                        ("grip-tip", id),
                        "拖动调整常用顺序",
                        div()
                            .id(("grip", id))
                            .aria_label("拖动调整常用顺序")
                            .cursor_grab()
                            .p_1()
                            .child(glyph("grip-vertical", 14.))
                            .on_drag(Drag(id), |drag, _, _, cx| cx.new(|_| Drag(drag.0))),
                    ))
            })
            .child(
                div()
                    .id(("select", id))
                    .debug_selector(move || format!("clip-content-{id}"))
                    .h_flex()
                    .items_center()
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .cursor_pointer()
                    .child(
                        div()
                            .flex_shrink_0()
                            .min_w(px(22.))
                            .px_1()
                            .h(px(20.))
                            .rounded(px(5.))
                            .text_center()
                            .text_size(px(11.))
                            .line_height(px(20.))
                            .bg(if selected { tint } else { cx.theme().muted })
                            .text_color(if selected {
                                cx.theme().primary_foreground
                            } else {
                                cx.theme().muted_foreground
                            })
                            .child((index + 1).to_string()),
                    )
                    .when_some(thumb, |d, image| {
                        d.child(
                            img(image)
                                .w(px(48.))
                                .h(px(32.))
                                .flex_shrink_0()
                                .object_fit(ObjectFit::Contain),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(entry.preview.clone()),
                    )
                    .on_click(cx.listener(move |v, e: &ClickEvent, w, cx| {
                        v.selected = Some(id);
                        v.search.update(cx, |s, cx| s.focus(w, cx));
                        if e.click_count() == 2 {
                            v.choose(id, true, w, cx);
                        }
                        cx.notify();
                    })),
            );
        let pin_tip = if starred {
            "移出常用"
        } else {
            "加入常用"
        };
        row = row
            .child(tipped(
                ("copy-tip", id),
                "仅复制",
                Button::new(("copy", id))
                    .small()
                    .ghost()
                    .icon(glyph("copy", 14.))
                    .accessibility_label("仅复制")
                    .disabled(self.busy)
                    .on_click(cx.listener(move |v, _, w, cx| v.choose(id, false, w, cx))),
            ))
            .child(tipped(
                ("pin-tip", id),
                pin_tip,
                Button::new(("pin", id))
                    .small()
                    .ghost()
                    .selected(starred)
                    .icon(
                        glyph(if starred { "pin-filled" } else { "pin" }, 15.)
                            .when(starred, |g| g.text_color(tint)),
                    )
                    .accessibility_label(pin_tip)
                    .on_click(move |_, w, cx| {
                        edit(
                            if starred {
                                Edit::Unfavorite(id)
                            } else {
                                Edit::Favorite(id)
                            },
                            w,
                            cx,
                        );
                    }),
            ));
        if !self.starred {
            row = row.child(tipped(
                ("delete-tip", id),
                "删除历史条目",
                Button::new(("delete", id))
                    .small()
                    .ghost()
                    .icon(glyph("trash", 14.))
                    .accessibility_label("删除历史条目")
                    .on_click(move |_, w, cx| {
                        edit(Edit::Delete(id), w, cx);
                    }),
            ));
        }
        row
    }
}
impl Render for Picker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let auto = cx.global::<Runtime>().config.quick_clip.auto_paste && self.target.is_some();
        let hint = if self.busy {
            "复制中…"
        } else if auto {
            "回车或双击粘贴"
        } else {
            "回车或双击复制"
        };
        let empty = if !self.search.read(cx).value().is_empty() {
            "没有匹配的内容"
        } else if self.starred {
            "点击历史条目旁的图钉，添加常用内容"
        } else {
            "复制文字或图片后，内容会出现在这里"
        };
        div()
            .v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_size(px(ui::BODY))
            .capture_action(cx.listener(
                |v, _: &gpui_kit::component::input::IndentInline, _, cx| {
                    v.starred = !v.starred;
                    v.refresh(true, cx);
                    cx.stop_propagation();
                },
            ))
            .capture_action(
                cx.listener(|v, _: &gpui_kit::component::input::Enter, w, cx| {
                    if let Some(id) = v.selected {
                        v.choose(id, true, w, cx);
                    }
                    cx.stop_propagation();
                }),
            )
            .capture_action(
                cx.listener(|_, _: &gpui_kit::component::input::Escape, w, cx| {
                    w.remove_window();
                    cx.stop_propagation();
                }),
            )
            .capture_key_down(cx.listener(Self::key))
            .child(
                div()
                    .h_flex()
                    .p_2()
                    .gap_1()
                    .items_center()
                    .children([(false, "历史"), (true, "常用")].into_iter().map(
                        |(starred, label)| {
                            Button::new(label)
                                .small()
                                .ghost()
                                .label(label)
                                .selected(self.starred == starred)
                                .on_click(cx.listener(move |v, _, w, cx| {
                                    v.starred = starred;
                                    v.refresh(true, cx);
                                    v.search.update(cx, |s, cx| s.focus(w, cx));
                                }))
                        },
                    ))
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.search)
                                .small()
                                .aria_label("搜索剪贴板")
                                .cleanable(true),
                        ),
                    )
                    .child(tipped(
                        "close-picker-tip",
                        "关闭 (Esc)",
                        Button::new("close-picker")
                            .small()
                            .ghost()
                            .icon(glyph("x", 15.))
                            .accessibility_label("关闭快捷剪贴板")
                            .on_click(|_, w, _| w.remove_window()),
                    )),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px_2()
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .when(self.rows.is_empty(), |d| {
                        d.child(ui::detail(cx).mt_8().text_center().child(empty))
                    })
                    .when(!self.rows.is_empty(), |d| {
                        d.child(
                            uniform_list(
                                "clips",
                                self.rows.len(),
                                cx.processor(|v, range: std::ops::Range<usize>, _, cx| {
                                    range.map(|i| v.row(i, cx)).collect::<Vec<_>>()
                                }),
                            )
                            .size_full()
                            .track_scroll(&self.scroll),
                        )
                    }),
            )
            .when_some(self.inline.clone(), |d, view| {
                d.child(div().h(px(110.)).flex_shrink_0().child(view))
            })
            .child(
                ui::detail(cx)
                    .h_flex()
                    .px_3()
                    .py_2()
                    .gap_3()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(format!("{} 条", self.rows.len()))
                    .child(div().flex_1())
                    .child("F3 贴图")
                    .child("Ctrl + 1–9")
                    .child(hint),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{Content, Session, Shelf, app, build};
    use gpui_kit::TestAppContext;
    #[test]
    fn enlarged_preview_fits_wide_tall_and_small_images() {
        use gpui_kit::{px, size};
        let area = size(px(800.), px(600.));
        assert_eq!(
            super::preview_size((4200, 2100), area),
            size(px(420.), px(210.))
        );
        assert_eq!(
            super::preview_size((1000, 3000), area),
            size(px(100.), px(300.))
        );
        assert_eq!(super::preview_size((16, 16), area), size(px(64.), px(64.)));
        let small = size(px(270.), px(80.));
        assert_eq!(
            super::preview_size((3000, 1500), small),
            size(px(160.), px(80.))
        );
    }
    #[test]
    fn placement_respects_work_area_and_keeps_preview_outside_picker() {
        use gpui_kit::{Bounds, point, px, size};
        let work = Bounds::new(point(px(-1300.), px(26.)), size(px(1300.), px(870.)));
        for (x, y) in [(-1300., 50.), (-5., 870.), (-780., 280.), (-540., 740.)] {
            let picker = super::place(work, point(px(x), px(y)), px(y - 20.), [540, 380]);
            assert_eq!(picker.size, size(px(540.), px(380.)));
            assert_eq!(work.intersect(&picker), picker);
            assert!(picker.top() > px(y) || picker.bottom() < px(y - 20.));
            let preview =
                super::detail_bounds(picker, work, px(y), &Content::Text("foo".repeat(200)))
                    .unwrap();
            assert!(!picker.intersects(&preview));
            assert_eq!(work.intersect(&preview), preview);
        }
        let full = super::place(work, work.center(), px(280.), [8000, 5000]);
        assert_eq!(full, work);
        assert!(super::detail_bounds(full, work, px(100.), &Content::Text("a".into())).is_none());
    }

    #[gpui_kit::test]
    fn selected_image_is_pinned_without_reading_the_system_clipboard(cx: &mut TestAppContext) {
        let (win, rx) = cx.update(|cx| {
            gpui_kit::init(cx);
            let rx = app::init_test_runtime(cx);
            let mut shelf = Shelf::default();
            for width in [160, 230] {
                shelf.record(
                    Content::Image(image::RgbaImage::new(width, 90)),
                    &Default::default(),
                    chrono::Utc::now(),
                );
            }
            cx.set_global(Session {
                shelf,
                ..Default::default()
            });
            let (win, picker) = build(None, None, cx).unwrap();
            let session = cx.global_mut::<Session>();
            session.picker = Some(win);
            session.view = Some(picker.downgrade());
            win.update(cx, |_, w, _| w.activate_window()).unwrap();
            (win, rx)
        });
        cx.run_until_parked();
        cx.simulate_keystrokes(win, "down");
        cx.update(|cx| {
            app::read_clipboard_command(app::Command::Paste, cx, || {
                panic!("unexpected clipboard read")
            })
        });
        let app::Event::Pin(image, None) = app::clipboard_test_event(&rx, cx) else {
            panic!("expected selected image")
        };
        assert_eq!(image.pixels.dimensions(), (160, 90));
        cx.update(|cx| {
            assert!(win.update(cx, |_, _, _| {}).is_err());
            assert!(!super::pin_selected(cx));
        });
    }

    #[gpui_kit::test]
    fn resize_survives_picker_close(cx: &mut TestAppContext) {
        use gpui_kit::{px, size};
        let win = cx.update(|cx| {
            gpui_kit::init(cx);
            app::init_test_runtime(cx);
            cx.set_global(Session::default());
            build(None, None, cx).unwrap().0
        });
        cx.run_until_parked();
        cx.simulate_window_resize(win, size(px(650.), px(514.)));
        cx.run_until_parked();
        cx.simulate_keystrokes(win, "escape");
        cx.run_until_parked();
        cx.update(|cx| {
            let (next, _) = build(None, None, cx).unwrap();
            next.update(cx, |_, w, _| {
                assert_eq!(w.viewport_size(), size(px(650.), px(514.)))
            })
            .unwrap();
        });
    }

    #[gpui_kit::test]
    fn picker_uses_filtered_rows_keyboard_and_stable_selection(cx: &mut TestAppContext) {
        let (window, view) = cx.update(|cx| {
            gpui_kit::init(cx);
            app::init_test_runtime(cx);
            let mut shelf = Shelf::default();
            for text in ["中文 alpha", "beta", "ALPHA"] {
                shelf.record(
                    Content::Text(text.into()),
                    &Default::default(),
                    chrono::Utc::now(),
                );
            }
            let pinned = shelf.history().nth(2).unwrap().clone();
            shelf.favorites.push(pinned);
            cx.set_global(Session {
                shelf,
                ..Default::default()
            });
            build(None, None, cx).unwrap()
        });
        cx.run_until_parked();
        cx.simulate_input(window, "alpha");
        cx.run_until_parked();
        cx.update(|cx| assert_eq!(view.read(cx).rows.len(), 2));
        cx.simulate_keystrokes(window, "down");
        cx.update(|cx| assert_eq!(view.read(cx).selected, Some(1)));
        cx.update(|cx| {
            cx.global_mut::<Session>().shelf.record(
                Content::Text("next alpha".into()),
                &Default::default(),
                chrono::Utc::now(),
            );
        });
        cx.run_until_parked();
        cx.update(|cx| assert_eq!(view.read(cx).selected, Some(1)));
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
        cx.update(|cx| {
            assert!(view.read(cx).starred);
            assert_eq!(view.read(cx).rows.len(), 1);
        });
        cx.simulate_keystrokes(window, "escape");
        cx.run_until_parked();
        cx.update(|cx| assert!(window.update(cx, |_, _, _| {}).is_err()));
    }
    #[gpui_kit::test]
    fn long_rows_fit_hover_and_scroll_to_last_item(cx: &mut TestAppContext) {
        use gpui_kit::{VisualTestContext, px};
        let (win, view) = cx.update(|cx| {
            gpui_kit::init(cx);
            app::init_test_runtime(cx);
            let mut shelf = Shelf::default();
            let config = Default::default();
            let now = chrono::Utc::now();
            for i in 1..=64 {
                shelf.record(
                    Content::Text(format!(
                        "第 {i} 条\n第二行预览\n{}",
                        "多行长文本".repeat(60)
                    )),
                    &config,
                    now,
                );
            }
            cx.set_global(Session {
                shelf,
                ..Default::default()
            });
            build(None, None, cx).unwrap()
        });
        cx.run_until_parked();
        let mut visual = VisualTestContext::from_window(win, cx);
        visual.update(|w, cx| {
            assert_eq!(view.read(cx).rows.len(), 64);
            let _ = w.draw(cx);
        });
        assert!(visual.debug_bounds("clip-content-1").is_none());
        let first = visual.debug_bounds("clip-content-64").expect("first row");
        assert!(first.right() <= visual.update(|w, _| w.viewport_size().width) - px(60.));
        let pos = first.center();
        visual.simulate_mouse_move(pos, None, Default::default());
        visual.update(|w, cx| {
            let _ = w.draw(cx);
        });
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(1200));
        cx.run_until_parked();
        visual.update(|w, cx| {
            w.simulate_next_frame(cx);
            let _ = w.draw(cx);
        });
        let preview = cx.update(|cx| view.read(cx).popup.expect("external preview"));
        let mut popup = VisualTestContext::from_window(preview, cx);
        popup.update(|w, cx| {
            let _ = w.draw(cx);
        });
        let tooltip = popup.debug_bounds("preview-text").expect("preview text");
        assert!(tooltip.size.height <= px(300.) && tooltip.size.height > px(36.));
        cx.simulate_keystrokes(win, "up");
        cx.run_until_parked();
        visual.update(|w, cx| {
            w.simulate_next_frame(cx);
            let _ = w.draw(cx);
            assert_eq!(view.read(cx).selected, Some(1));
        });
        assert!(visual.debug_bounds("clip-content-1").is_some());
        cx.update(|cx| assert!(preview.update(cx, |_, _, _| {}).is_err()));
    }
}
