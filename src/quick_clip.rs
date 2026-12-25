//! Opt-in local clipboard picker. Database writes are serialized off the UI thread.
mod resize;
mod worker;
use crate::{
    app::{self, Runtime},
    ui,
    ui::{glyph, tipped},
    window_pool::{self, Role},
};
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

const PREVIEW_KEY: &str = if cfg!(target_os = "macos") {
    "⌘P"
} else {
    "Ctrl+P"
};

fn row_height(cx: &App) -> Pixels {
    ui::spacing(cx, 44., 36.)
}

#[derive(Default)]
struct Session {
    shelf: Shelf,
    picker: Option<AnyWindowHandle>,
    view: Option<WeakEntity<Picker>>,
    opening: Option<Task<()>>,
    worker: Option<worker::Worker>,
    finished: Option<worker::Finished>,
    loading: bool,
    _task: Option<Task<()>>,
    error: Option<String>,
}
impl Global for Session {}

pub fn sync(cx: &mut App) {
    if let Some(handle) = cx.try_global::<Session>().and_then(|s| s.picker) {
        let _ = handle.update(cx, |_, w, cx| close_picker(w, cx));
    }
    let config = cx.global::<Runtime>().config.quick_clip.clone();
    let previous = cx.try_global::<Session>().and_then(|s| s.finished.clone());
    if !config.enabled
        && let Some(worker) = cx.try_global::<Session>().and_then(|s| s.worker.as_ref())
    {
        worker.disable();
        if let Some(done) = previous.clone() {
            cx.spawn(async move |cx| {
                if let Ok(false) = done.recv().await {
                    cx.update(|cx| {
                        storage_error("已停止记录，但未能清空历史。请检查数据库文件权限。", cx)
                    });
                }
            })
            .detach();
        }
    }
    // Dropping the old sender drains queued edits and then closes its connection.
    cx.set_global(Session {
        finished: previous.clone(),
        ..Default::default()
    });
    if !config.enabled {
        return;
    }
    let Ok((worker, updates, finished)) = worker::Worker::start(config, previous) else {
        storage_error("无法启动剪贴板存储，请重启应用。", cx);
        return;
    };
    let task = cx.spawn(async move |cx| {
        while let Ok(update) = updates.recv().await {
            cx.update(|cx| match update {
                Ok(shelf) => {
                    let session = cx.global_mut::<Session>();
                    session.shelf = shelf;
                    session.loading = false;
                    session.error = None;
                }
                Err(message) => storage_error(message, cx),
            });
        }
    });
    let session = cx.global_mut::<Session>();
    session.loading = true;
    session.worker = Some(worker);
    session.finished = Some(finished);
    session._task = Some(task);
}

fn storage_error(message: &str, cx: &mut App) {
    let session = cx.global_mut::<Session>();
    session.loading = false;
    session.error = Some(message.into());
    if let Some(handle) = session.picker.or(cx.global::<Runtime>().settings) {
        let _ = handle.update(cx, |_, w, cx| ui::notify(w, message.to_owned(), true, cx));
    }
}

pub fn shutdown(cx: &mut App) -> Option<worker::Finished> {
    cx.try_global::<Session>()?;
    let session = cx.global_mut::<Session>();
    session._task.take();
    session.worker.take();
    session.finished.take()
}

fn edit(edit: Edit, w: &mut Window, cx: &mut App) {
    let Some(session) = cx.try_global::<Session>() else {
        return;
    };
    let Some(reply) = session.worker.as_ref().and_then(|worker| worker.edit(edit)) else {
        ui::notify(
            w,
            session
                .error
                .clone()
                .unwrap_or_else(|| "剪贴板忙，请重试".into()),
            true,
            cx,
        );
        return;
    };
    let handle = w.window_handle();
    cx.spawn(async move |cx| {
        let result = reply.recv().await;
        let (message, failed) = match result {
            Ok(Ok(())) if matches!(edit, Edit::Clear) => {
                ("已清空历史，常用内容已保留".to_owned(), false)
            }
            Ok(Ok(())) => return,
            Ok(Err(e)) => (format!("剪贴板修改未保存：{e}"), true),
            Err(_) => ("剪贴板存储不可用，请重启应用".to_owned(), true),
        };
        let _ = handle.update(cx, |_, w, cx| ui::notify(w, message, failed, cx));
    })
    .detach();
}

pub fn clear(w: &mut Window, cx: &mut App) {
    edit(Edit::Clear, w, cx);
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
    if let Some(worker) = cx.try_global::<Session>().and_then(|s| s.worker.as_ref()) {
        worker.refresh(cx.global::<Runtime>().config.quick_clip.clone());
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
        && h.update(cx, |_, w, cx| close_picker(w, cx)).is_ok()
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
            let error = session.error.clone();
            let _ = handle.update(cx, |_, w, cx| {
                w.activate_window();
                if let Some(error) = error {
                    ui::notify(w, error, true, cx);
                }
            });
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

fn close_picker(w: &mut Window, cx: &mut App) {
    if cx.global::<Session>().picker == Some(w.window_handle()) {
        let session = cx.global_mut::<Session>();
        session.picker = None;
        session.view = None;
    }
    window_pool::park(Role::Clipboard, w, cx);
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
    window_pool::open(
        Role::Clipboard,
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
            #[cfg(target_os = "windows")]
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
    hovered: Option<u64>,
    rows: Vec<Arc<Entry>>,
    thumbnails: HashMap<u64, Arc<RenderImage>>,
    scroll: UniformListScrollHandle,
    busy: bool,
    initial_size: gpui_kit::Size<Pixels>,
    preview_id: Option<u64>,
    popup: Option<AnyWindowHandle>,
    detail: Option<Entity<Detail>>,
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
                close_picker(w, cx);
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
            hovered: None,
            rows: Vec::new(),
            thumbnails: HashMap::new(),
            scroll: UniformListScrollHandle::new(),
            busy: false,
            initial_size: w.viewport_size(),
            preview_id: None,
            popup: None,
            detail: None,
            resized: None,
        };
        view.refresh(true, cx);
        view
    }
    fn refresh(&mut self, reset: bool, cx: &mut Context<Self>) {
        self.dismiss(cx);
        self.hovered = None;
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
            if this.upgrade().is_none() {
                return;
            }
            let _ = handle.update(cx, |_, w, cx| match result {
                Ok(image) => {
                    close_picker(w, cx);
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
                this.update(cx, |v, cx| {
                    v.busy = false;
                    cx.notify();
                })
                .ok()?;
                let Ok(version) = result else {
                    ui::notify(w, "写入剪贴板失败，请重试", true, cx);
                    return None;
                };
                if !accept {
                    ui::notify(w, "已复制", false, cx);
                    return None;
                }
                if !w.is_window_active() {
                    close_picker(w, cx);
                    return None;
                }
                if let Some(t) = target {
                    if let Err(e) = t.restore() {
                        ui::notify(w, e.to_string(), true, cx);
                        return None;
                    }
                    close_picker(w, cx);
                    Some((t, version))
                } else {
                    close_picker(w, cx);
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
    let height = (content_size.height + px(50.)).max(px(100.)).min(height);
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
    id: u64,
    // Only the current entry owns a texture task. Switching rows drops the
    // previous task so a late image cannot replace the new selection.
    _loading: Option<Task<()>>,
    text: Option<SharedString>,
    image: Option<Arc<RenderImage>>,
    label: String,
    bounds: gpui_kit::Size<Pixels>,
    resizable: bool,
    drag: Option<resize::Resize>,
}
impl Detail {
    fn open(
        entry: Arc<Entry>,
        available: gpui_kit::Size<Pixels>,
        external: bool,
        w: &Window,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx| {
            cx.on_release(|v: &mut Self, cx| v.release_image(cx))
                .detach();
            Self::content(entry, available, external, w, cx)
        })
    }

    fn release_image(&mut self, cx: &mut App) {
        if let Some(texture) = self.image.take() {
            cx.defer(move |cx| cx.drop_image(texture, None));
        }
    }

    fn content(
        entry: Arc<Entry>,
        available: gpui_kit::Size<Pixels>,
        external: bool,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let id = entry.id;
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
                    id,
                    _loading: None,
                    text: Some(text[..end].to_owned().into()),
                    image: None,
                    label,
                    bounds: available,
                    resizable: false,
                    drag: None,
                }
            }
            Content::Image(image) => {
                // Keep a bounded texture for the whole drag. Resizing only changes layout.
                let longest = image.width().max(image.height()) as f32;
                let scale = (1280. * w.scale_factor()).min(2560.) / longest;
                let label = entry.preview.clone();
                let loading = cx.spawn(async move |this, cx| {
                    let texture = cx
                        .background_executor()
                        .spawn(async move {
                            let Content::Image(image) = &entry.content else {
                                unreachable!()
                            };
                            app::texture_scaled(image, scale)
                        })
                        .await;
                    let _ = this.update(cx, |v, cx| {
                        if v.id == id {
                            v.image = Some(texture);
                            cx.notify();
                        }
                    });
                });
                Self {
                    id,
                    _loading: Some(loading),
                    text: None,
                    image: None,
                    label,
                    bounds: available,
                    resizable: external,
                    drag: None,
                }
            }
        }
    }
}
impl Render for Detail {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = div()
            .relative()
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
            .child(ui::detail(cx).px_1().truncate().child(self.label.clone()))
            .child(if let Some(text) = &self.text {
                div()
                    .id(("clip-text", self.id))
                    .debug_selector(|| "preview-text".to_string())
                    .w(self.bounds.width)
                    .max_h(self.bounds.height)
                    .overflow_y_scroll()
                    .whitespace_normal()
                    .child(text.clone())
                    .into_any_element()
            } else {
                div()
                    .debug_selector(|| "clip-image".into())
                    .w_full()
                    .min_h_0()
                    .flex_1()
                    .bg(cx.theme().muted)
                    .when_some(self.image.clone(), |d, image| {
                        d.child(img(image).size_full().object_fit(ObjectFit::Contain))
                    })
                    .into_any_element()
            })
            .when(self.resizable, |d| resize::handles(d, cx));
        ui::appear("clipboard-preview", content, 160, cx)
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
        self.preview_id = None;
        self.detail = None;
        if let Some(window) = self.popup.take() {
            let _ = window.update(cx, |_, w, cx| {
                window_pool::park(Role::ClipboardDetail, w, cx)
            });
        }
    }

    fn toggle_preview(&mut self, id: u64, w: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |s, cx| s.focus(w, cx));
        if self.preview_id == Some(id) {
            self.dismiss(cx);
        } else if let Some(index) = self.rows.iter().position(|e| e.id == id) {
            self.selected = Some(id);
            self.preview(index, w, cx);
        }
        cx.notify();
    }

    fn escape(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.preview_id.is_some() {
            self.dismiss(cx);
            cx.notify();
        } else {
            close_picker(w, cx);
        }
    }

    fn preview(&mut self, index: usize, w: &Window, cx: &mut Context<Self>) {
        let entry = self.rows[index].clone();
        let area = w.display(cx).and_then(|display| {
            // Anchor to the row, even when preview was opened from the keyboard
            // with the pointer outside the picker.
            let scroll = &self.scroll.0.borrow().base_handle;
            let list = scroll.bounds();
            let center = list.top() + scroll.offset().y + row_height(cx) * (index as f32 + 0.5);
            let row_y = w.bounds().top() + center.clamp(list.top(), list.bottom());
            let work = display.visible_bounds();
            let bounds = detail_bounds(w.bounds(), work, row_y, &entry.content).or_else(|| {
                // With no free edge keep the image resizable, leaving the list header accessible.
                if !matches!(entry.content, Content::Image(_)) {
                    return None;
                }
                let area = work.intersect(&w.bounds());
                let available = size(area.size.width - px(24.), area.size.height - px(68.));
                if available.width < px(160.) || available.height < px(100.) {
                    return None;
                }
                Some(Bounds::new(
                    area.origin + point(px(12.), px(54.)),
                    size(
                        available.width.min(px(442.)),
                        available.height.min(px(350.)),
                    ),
                ))
            })?;
            Some((bounds, display.id()))
        });
        if let Some((bounds, display)) = area {
            let available = size(bounds.size.width - px(22.), bounds.size.height - px(50.));
            // Reuse the non-activating window and its root. Reopening it per
            // keystroke can steal focus or flash a blank panel during key repeat.
            if let (Some(handle), Some(detail)) = (self.popup, &self.detail)
                && handle
                    .update(cx, |_, popup, cx| {
                        detail.update(cx, |v, cx| {
                            v.release_image(cx);
                            *v = Detail::content(entry.clone(), available, true, popup, cx);
                            cx.notify();
                        });
                        resize::place(popup, bounds, cx);
                    })
                    .is_ok()
            {
                self.preview_id = Some(entry.id);
                return;
            }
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
            match window_pool::open(Role::ClipboardDetail, options, cx, |w, cx| {
                app::apply_style(
                    w,
                    snip_platform::WindowStyle {
                        no_activate: true,
                        ..Default::default()
                    },
                );
                Detail::open(item, available, true, w, cx)
            }) {
                Ok((window, detail)) => {
                    self.preview_id = Some(entry.id);
                    self.detail = Some(detail);
                    self.popup = Some(window);
                    return;
                }
                Err(e) => tracing::warn!("预览窗口不可用：{e}"),
            }
        }
        // No free edge on a small work area: reserve space instead of covering rows.
        self.dismiss(cx);
        self.preview_id = Some(entry.id);
        self.detail = Some(Detail::open(
            entry,
            size(w.viewport_size().width - px(22.), px(60.)),
            false,
            w,
            cx,
        ));
    }
    fn key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if key.key == "p" && key.modifiers.secondary() && key.modifiers.number_of_modifiers() == 1 {
            if !event.is_held
                && !self.busy
                && let Some(id) = self.selected
            {
                self.toggle_preview(id, w, cx);
            }
            cx.stop_propagation();
            w.prevent_default();
            return;
        }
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
            "escape" => self.escape(w, cx),
            "f3" if !event.is_held && !key.modifiers.control => self.pin(w, cx),
            "tab" => {
                self.starred = !self.starred;
                self.refresh(true, cx);
            }
            "up" | "down" if len > 0 => {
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
                if self.preview_id.is_some() && self.preview_id != self.selected {
                    self.preview(index, w, cx);
                }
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
        // Reserve one column across the entire filtered list. Otherwise the
        // leading edge jumps at 10, 100, ... as the virtual rows scroll.
        let digits = self.rows.len().ilog10() + 1;
        let number_width = (digits * 7 + 8).max(22) as f32;
        let thumb = entry.thumbnail.as_ref().map(|thumb| {
            self.thumbnails
                .entry(id)
                .or_insert_with(|| app::texture(thumb))
                .clone()
        });

        let mut row = div()
            .id(("clip", id))
            .w_full()
            .min_w_0()
            .h_flex()
            .items_center()
            .h(row_height(cx))
            .on_hover(cx.listener(move |v, over: &bool, _, cx| {
                let next = if *over {
                    Some(id)
                } else if v.hovered == Some(id) {
                    None
                } else {
                    return;
                };
                if v.hovered != next {
                    v.hovered = next;
                    cx.notify();
                }
            }))
            .gap_1()
            .px_1()
            .rounded_md()
            .when(selected, |d| d.bg(cx.theme().list_active))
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
                            .debug_selector(move || format!("clip-index-{id}"))
                            .flex_shrink_0()
                            .w(px(number_width))
                            .h(px(20.))
                            .rounded(px(5.))
                            .text_center()
                            .text_size(px(11.))
                            .line_height(px(20.))
                            .text_color(cx.theme().muted_foreground)
                            .when(selected, |d| {
                                d.bg(tint).text_color(cx.theme().primary_foreground)
                            })
                            .child((index + 1).to_string()),
                    )
                    .when_some(thumb, |d, image| {
                        d.child(
                            img(image)
                                .w(px(48.))
                                .h(ui::spacing(cx, 32., 26.))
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
                        if v.preview_id != Some(id) {
                            v.dismiss(cx);
                        }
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
        let open = self.preview_id == Some(id);
        let preview_tip: SharedString = if open {
            "收起预览 (Esc)".into()
        } else if selected {
            format!("预览内容 ({PREVIEW_KEY})").into()
        } else {
            "预览内容".into()
        };
        // Keep preview and favorite targets anchored at the trailing edge.
        let expanded = selected || self.hovered == Some(id) || open;
        if expanded {
            row = row.child(tipped(
                ("copy-tip", id),
                "仅复制",
                Button::new(("copy", id))
                    .debug_selector(move || format!("clip-copy-{id}"))
                    .small()
                    .ghost()
                    .icon(glyph("copy", 14.))
                    .accessibility_label("仅复制")
                    .disabled(self.busy)
                    .on_click(cx.listener(move |v, _, w, cx| v.choose(id, false, w, cx))),
            ));
        }
        if expanded && !self.starred {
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
        if expanded || starred {
            row = row.child(tipped(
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
        }
        row.child(tipped(
            ("preview-tip", id),
            preview_tip.clone(),
            Button::new(("preview", id))
                .small()
                .ghost()
                .selected(open)
                .disabled(self.busy)
                .icon(
                    glyph(if open { "eye-off" } else { "eye" }, 15.)
                        .when(open, |g| g.text_color(tint)),
                )
                .accessibility_label(preview_tip)
                .on_click(cx.listener(move |v, _, w, cx| v.toggle_preview(id, w, cx)))
                .debug_selector(move || format!("clip-preview-{id}")),
        ))
    }

    fn empty_state(&self, cx: &App) -> Div {
        let (icon, title, message) = if cx.global::<Session>().loading {
            ("clipboard-list", "正在恢复剪贴板历史…", "")
        } else if cx.global::<Session>().error.is_some() {
            ("info", "剪贴板存储不可用", "请检查存储空间和访问权限")
        } else if !self.search.read(cx).value().trim().is_empty() {
            ("search", "没有匹配的内容", "试试其他关键词，或清空搜索")
        } else if self.starred {
            ("pin", "暂无常用内容", "点击历史条目旁的图钉即可添加")
        } else {
            (
                "clipboard-list",
                "暂无历史记录",
                "复制的文字或图片会出现在这里",
            )
        };
        div()
            .v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_1()
            .child(glyph(icon, 22.).text_color(cx.theme().muted_foreground))
            .child(
                div()
                    .debug_selector(|| "clip-empty".into())
                    .font_weight(FontWeight::MEDIUM)
                    .child(title),
            )
            .when(!message.is_empty(), |d| {
                d.child(ui::detail(cx).child(message))
            })
    }

    fn footer(&self, w: &Window, cx: &App) -> Div {
        let auto = cx.global::<Runtime>().config.quick_clip.auto_paste && self.target.is_some();
        let wide = w.viewport_size().width >= px(460.);
        let hint = match (auto, wide) {
            (true, true) => "或双击粘贴",
            (false, true) => "或双击复制",
            (true, false) => "粘贴",
            (false, false) => "复制",
        };
        ui::detail(cx)
            .debug_selector(|| "clip-footer".into())
            .h_flex()
            .px_3()
            .py_2()
            .gap_2()
            .whitespace_nowrap()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(format!("{} 条", self.rows.len()))
            .child(div().flex_1())
            .items_center()
            .when(self.busy, |d| d.child("处理中…"))
            .when(!self.busy && self.rows.is_empty(), |d| {
                d.child(ui::key_hint(
                    "Tab",
                    if self.starred {
                        "切换到历史"
                    } else {
                        "切换到常用"
                    },
                    cx,
                ))
                .child(ui::key_hint("Esc", "关闭", cx))
            })
            .when(!self.busy && !self.rows.is_empty(), |d| {
                d.child(
                    if self.preview_id.is_some() {
                        ui::key_hint("Esc", "收起预览", cx)
                    } else {
                        ui::key_hint(PREVIEW_KEY, "预览", cx)
                    }
                    .debug_selector(|| "clip-preview-hint".into()),
                )
                .child(ui::key_hint("F3", "贴图", cx))
                .when(wide && self.rows.len() > 1, |d| {
                    d.child(ui::key_hint("Ctrl + 1–9", "快选", cx))
                })
                .child(ui::key_hint("Enter", hint, cx).debug_selector(|| "clip-enter-hint".into()))
            })
    }
}
impl Render for Picker {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.search.read(cx).focus_handle(cx).is_focused(w);
        let close_style = ButtonCustomVariant::new(cx)
            .color(cx.theme().foreground.opacity(0.08))
            .foreground(cx.theme().foreground)
            .hover(cx.theme().danger.opacity(0.16))
            .active(cx.theme().danger.opacity(0.28));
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
                cx.listener(|v, _: &gpui_kit::component::input::Escape, w, cx| {
                    v.escape(w, cx);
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
                                .when(self.starred == starred, |b| {
                                    b.bg(cx.theme().list_active).text_color(cx.theme().primary)
                                })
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
                                .h(px(26.))
                                .focus_bordered(false)
                                .border_color(if focused {
                                    cx.theme().primary.opacity(0.46)
                                } else {
                                    cx.theme().border
                                })
                                .bg(cx.theme().muted.opacity(0.50))
                                .rounded(px(8.))
                                .prefix(
                                    glyph("search", 14.).text_color(cx.theme().muted_foreground),
                                )
                                .aria_label("搜索剪贴板")
                                .when(!self.search.read(cx).value().is_empty(), |input| {
                                    input.suffix(tipped(
                                        "clear-filter-tip",
                                        "清空搜索",
                                        Button::new("clear-filter")
                                            .debug_selector(|| "clip-clear-filter".into())
                                            .xsmall()
                                            .ghost()
                                            .rounded(px(10.))
                                            .icon(glyph("x", 12.))
                                            .accessibility_label("清空搜索")
                                            .on_click(cx.listener(|v, _, w, cx| {
                                                v.search.update(cx, |s, cx| {
                                                    s.clean(w, cx);
                                                    s.focus(w, cx);
                                                });
                                            })),
                                    ))
                                }),
                        ),
                    )
                    .child(tipped(
                        "close-picker-tip",
                        "关闭快捷剪贴板",
                        Button::new("close-picker")
                            .small()
                            .size(px(24.))
                            .custom(close_style)
                            .rounded(px(20.))
                            .icon(glyph("x", 14.))
                            .accessibility_label("关闭快捷剪贴板")
                            .on_click(|_, w, cx| close_picker(w, cx)),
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
                    .when(self.rows.is_empty(), |d| d.child(self.empty_state(cx)))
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
            .when_some(
                self.detail.clone().filter(|_| self.popup.is_none()),
                |d, view| d.child(div().h(px(110.)).flex_shrink_0().child(view)),
            )
            .child(self.footer(w, cx))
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
        let mut list = gpui_kit::VisualTestContext::from_window(window, cx);
        list.update(|w, cx| {
            let _ = w.draw(cx);
        });
        let clear = list.debug_bounds("clip-clear-filter").unwrap().center();
        list.simulate_click(clear, Default::default());
        cx.run_until_parked();
        cx.update(|cx| assert_eq!(view.read(cx).rows.len(), 3));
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
    fn narrow_picker_keeps_indices_and_hints_aligned_across_states(cx: &mut TestAppContext) {
        use gpui_kit::{VisualTestContext, px, size};
        let (win, view) = cx.update(|cx| {
            gpui_kit::init(cx);
            app::init_test_runtime(cx);
            let mut shelf = Shelf::default();
            let config = Default::default();
            for i in 1..=105 {
                shelf.record(
                    Content::Text(format!("内容 {i}")),
                    &config,
                    chrono::Utc::now(),
                );
            }
            cx.set_global(Session {
                shelf,
                ..Default::default()
            });
            build(None, None, cx).unwrap()
        });
        cx.run_until_parked();
        cx.simulate_window_resize(win, size(px(350.), px(240.)));
        cx.run_until_parked();
        let mut list = VisualTestContext::from_window(win, cx);
        let draw = |list: &mut VisualTestContext| {
            list.update(|w, cx| {
                w.simulate_next_frame(cx);
                let _ = w.draw(cx);
            });
        };
        draw(&mut list);
        let first = list.debug_bounds("clip-index-105").unwrap();
        let footer = list.debug_bounds("clip-footer").unwrap();
        let enter = list.debug_bounds("clip-enter-hint").unwrap();
        assert!(enter.right() <= footer.right() && enter.bottom() <= footer.bottom());
        cx.simulate_keystrokes(win, "up");
        cx.run_until_parked();
        draw(&mut list);
        let last = list.debug_bounds("clip-index-1").unwrap();
        assert_eq!(first.right(), last.right());
        cx.simulate_keystrokes(win, "secondary-p");
        cx.run_until_parked();
        draw(&mut list);
        cx.update(|cx| assert_eq!(view.read(cx).preview_id, Some(1)));
        let preview = list.debug_bounds("clip-preview-hint").unwrap();
        assert!(preview.right() <= list.debug_bounds("clip-enter-hint").unwrap().left());
        cx.simulate_keystrokes(win, "secondary-p");
        cx.run_until_parked();
        cx.update(|cx| assert_eq!(view.read(cx).preview_id, None));
        cx.simulate_keystrokes(win, "secondary-p");
        cx.run_until_parked();
        cx.simulate_keystrokes(win, "escape");
        cx.run_until_parked();
        cx.update(|cx| assert_eq!(view.read(cx).preview_id, None));
        cx.simulate_input(win, "zzz");
        cx.run_until_parked();
        draw(&mut list);
        let empty = list.debug_bounds("clip-empty").unwrap();
        assert!(empty.bottom() < footer.top());
        assert!(list.debug_bounds("clip-preview-hint").is_none());
        assert!(list.debug_bounds("clip-enter-hint").is_none());
        cx.simulate_keystrokes(win, "secondary-p");
        cx.run_until_parked();
        cx.update(|cx| assert_eq!(view.read(cx).preview_id, None));
    }

    #[gpui_kit::test]
    fn image_preview_resizes_and_toggles_without_closing_picker(cx: &mut TestAppContext) {
        use gpui_kit::{MouseButton, VisualTestContext, px, size};
        let (win, view) = cx.update(|cx| {
            gpui_kit::init(cx);
            app::init_test_runtime(cx);
            let mut shelf = Shelf::default();
            shelf.record(
                Content::Image(image::RgbaImage::new(480, 240)),
                &Default::default(),
                chrono::Utc::now(),
            );
            cx.set_global(Session {
                shelf,
                ..Default::default()
            });
            build(None, None, cx).unwrap()
        });
        cx.run_until_parked();
        let mut list = VisualTestContext::from_window(win, cx);
        list.update(|w, cx| {
            let _ = w.draw(cx);
        });
        let action = list.debug_bounds("clip-preview-1").unwrap().center();
        list.simulate_click(action, Default::default());
        cx.run_until_parked();
        let handle = cx.update(|cx| view.read(cx).popup.unwrap());
        let mut popup = VisualTestContext::from_window(handle, cx);
        popup.update(|w, cx| {
            let _ = w.draw(cx);
        });
        let grip = popup.debug_bounds("clip-grip-se").unwrap().center();
        let initial = popup.debug_bounds("clip-image").unwrap();
        #[cfg(target_os = "macos")]
        let before = popup.update(|w, _| w.bounds().size);
        popup.simulate_mouse_down(grip, MouseButton::Left, Default::default());
        popup.simulate_mouse_move(
            grip - gpui_kit::point(px(30.), px(20.)),
            MouseButton::Left,
            Default::default(),
        );
        popup.simulate_mouse_up(grip, MouseButton::Left, Default::default());
        cx.run_until_parked();
        #[cfg(target_os = "macos")]
        assert_eq!(
            popup.update(|w, _| w.bounds().size),
            size(before.width - px(30.), before.height - px(20.))
        );
        cx.simulate_window_resize(handle, size(px(590.), px(380.)));
        popup.update(|w, cx| {
            w.simulate_next_frame(cx);
            let _ = w.draw(cx);
        });
        let resized = popup.debug_bounds("clip-image").unwrap();
        assert!(
            resized.size.width > initial.size.width && resized.size.height > initial.size.height
        );
        for corner in [
            "clip-grip-nw",
            "clip-grip-ne",
            "clip-grip-sw",
            "clip-grip-se",
        ] {
            let grip = popup.debug_bounds(corner).unwrap();
            assert!(grip.left() >= px(0.) && grip.right() <= px(590.));
            assert!(grip.top() >= px(0.) && grip.bottom() <= px(380.));
        }
        list.simulate_click(action, Default::default());
        cx.run_until_parked();
        cx.update(|cx| {
            assert_eq!(view.read(cx).preview_id, None);
            assert!(handle.update(cx, |_, _, _| ()).is_err());
            assert!(win.update(cx, |_, _, _| ()).is_ok());
        });
    }

    #[gpui_kit::test]
    fn long_rows_require_manual_preview_and_scroll_to_last_item(cx: &mut TestAppContext) {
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
        let second = visual.debug_bounds("clip-content-63").unwrap();
        let eye = visual.debug_bounds("clip-preview-63").unwrap();
        assert!(visual.debug_bounds("clip-copy-63").is_none());
        visual.simulate_mouse_move(second.center(), None, Default::default());
        cx.run_until_parked();
        visual.update(|w, cx| {
            let _ = w.draw(cx);
        });
        assert!(visual.debug_bounds("clip-copy-63").is_some());
        assert_eq!(eye, visual.debug_bounds("clip-preview-63").unwrap());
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
        cx.update(|cx| {
            assert!(
                view.read(cx).preview_id.is_none(),
                "hover must not open previews"
            )
        });
        let button = visual
            .debug_bounds("clip-preview-64")
            .expect("preview action")
            .center();
        visual.simulate_click(button, Default::default());
        cx.run_until_parked();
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
        cx.update(|cx| {
            assert_eq!(view.read(cx).preview_id, Some(1));
            assert_eq!(view.read(cx).popup, Some(preview));
        });
        cx.simulate_keystrokes(win, "down");
        cx.run_until_parked();
        cx.update(|cx| {
            assert_eq!(view.read(cx).preview_id, Some(64));
            assert_eq!(view.read(cx).popup, Some(preview));
        });
    }

    #[gpui_kit::test]
    fn arrows_follow_manual_preview_and_keep_focus_across_images_and_text(cx: &mut TestAppContext) {
        use gpui_kit::{Focusable, VisualTestContext};
        let (win, view) = cx.update(|cx| {
            gpui_kit::init(cx);
            app::init_test_runtime(cx);
            let mut shelf = Shelf::default();
            for content in [
                Content::Text("last".into()),
                Content::Image(image::RgbaImage::new(480, 240)),
                Content::Text("first".into()),
            ] {
                shelf.record(content, &Default::default(), chrono::Utc::now());
            }
            cx.set_global(Session {
                shelf,
                ..Default::default()
            });
            build(None, None, cx).unwrap()
        });
        cx.run_until_parked();
        let mut list = VisualTestContext::from_window(win, cx);
        list.update(|w, cx| {
            w.activate_window();
            let _ = w.draw(cx);
        });
        let eye = list.debug_bounds("clip-preview-3").unwrap().center();
        list.simulate_click(eye, Default::default());
        cx.run_until_parked();
        let preview = cx.update(|cx| view.read(cx).popup.unwrap());
        for (keys, id, expected) in [
            ("down", 2, None),
            ("down", 1, Some("last")),
            ("up up", 3, Some("first")),
            ("down down down down", 2, None),
        ] {
            cx.simulate_keystrokes(win, keys);
            cx.run_until_parked();
            list.update(|w, cx| {
                let picker = view.read(cx);
                assert_eq!(picker.selected, Some(id));
                assert_eq!(picker.preview_id, Some(id));
                assert_eq!(picker.popup, Some(preview));
                assert!(picker.search.read(cx).focus_handle(cx).is_focused(w));
            });
            let mut popup = VisualTestContext::from_window(preview, cx);
            popup.update(|w, cx| {
                w.simulate_next_frame(cx);
                let _ = w.draw(cx);
                let detail = gpui_kit::base::Root::read(w, cx)
                    .view()
                    .clone()
                    .downcast::<super::Detail>()
                    .unwrap();
                let detail = detail.read(cx);
                assert_eq!(detail.text.as_deref(), expected);
                assert_eq!(detail.image.is_some(), expected.is_none());
            });
            assert_eq!(
                popup.debug_bounds("clip-grip-se").is_some(),
                expected.is_none()
            );
        }
        cx.simulate_keystrokes(win, "escape down");
        cx.run_until_parked();
        cx.update(|cx| {
            assert!(view.read(cx).popup.is_none());
            assert!(view.read(cx).preview_id.is_none());
            assert!(preview.update(cx, |_, _, _| ()).is_err());
        });
        cx.simulate_keystrokes(win, "secondary-p up");
        let reopened = cx.update(|cx| view.read(cx).popup.unwrap());
        drop(view);
        list.deactivate_window();
        cx.run_until_parked();
        cx.update(|cx| {
            assert!(win.update(cx, |_, _, _| ()).is_err());
            assert!(reopened.update(cx, |_, _, _| ()).is_err());
        });
    }

    #[gpui_kit::test]
    fn inline_preview_follows_selection_when_no_free_edge_exists(cx: &mut TestAppContext) {
        let (win, view) = cx.update(|cx| {
            gpui_kit::init(cx);
            app::init_test_runtime(cx);
            let mut shelf = Shelf::default();
            for text in ["first", "second"] {
                shelf.record(
                    Content::Text(text.into()),
                    &Default::default(),
                    chrono::Utc::now(),
                );
            }
            cx.set_global(Session {
                shelf,
                ..Default::default()
            });
            let display = cx.primary_display().unwrap();
            build(None, Some((display.visible_bounds(), display.id())), cx).unwrap()
        });
        cx.run_until_parked();
        cx.simulate_keystrokes(win, "secondary-p");
        for (key, text) in [("up", "first"), ("down", "second")] {
            cx.simulate_keystrokes(win, key);
            cx.update(|cx| {
                let picker = view.read(cx);
                assert!(picker.popup.is_none());
                let detail = picker.detail.as_ref().unwrap().read(cx);
                assert_eq!(detail.text.as_deref(), Some(text));
                assert_eq!(Some(detail.id), picker.selected);
            });
        }
        cx.simulate_input(win, "s");
        cx.update(|cx| assert!(view.read(cx).detail.is_none()));
    }
}
