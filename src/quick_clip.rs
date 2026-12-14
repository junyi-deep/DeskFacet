//! Opt-in clipboard picker. Only explicitly starred entries survive the session.
use crate::{
    app::{self, Runtime},
    ui,
    ui::glyph,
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

#[derive(Default)]
struct Session {
    shelf: Shelf,
    picker: Option<AnyWindowHandle>,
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
        loop {
            let edit = smol::future::or(async { rx.recv().await.ok().flatten() }, async {
                smol::Timer::after(Duration::from_millis(220)).await;
                None
            })
            .await;
            let version = native::sequence();
            if edit.is_none() && version == seen {
                continue;
            }
            let file = path.clone();
            let (updated, result) = smol::unblock(move || {
                let result = if let Some(edit) = edit {
                    shelf.edit(edit, &file).map(|_| true)
                } else {
                    native::snapshot(version)
                        .map(|content| content.is_some_and(|item| shelf.record(item)))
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
        shelf.record(Content::Text(item.into()));
    }
    shelf.record(Content::Image(image));
    shelf.record(Content::Text("会议记录 · 产品体验".into()));
    shelf.favorites.push(shelf.history[2].clone());
    cx.set_global(Session {
        shelf,
        ..Session::default()
    });
    cx.global_mut::<Runtime>().config.quick_clip.enabled = true;
    open(cx);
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
    if let Some(tx) = &cx.global::<Session>().edits {
        let _ = tx.try_send(None);
    }
    let target = if crate::is_docs_demo() {
        None
    } else {
        PasteTarget::capture()
    };
    cx.activate(true);
    let result = build(target, cx);
    match result {
        Ok((handle, _)) => {
            cx.global_mut::<Session>().picker = Some(handle);
            let _ = handle.update(cx, |_, w, _| w.activate_window());
        }
        Err(e) => app::status(cx, format!("打开快捷剪贴板失败：{e}")),
    }
}
fn build(
    target: Option<PasteTarget>,
    cx: &mut App,
) -> anyhow::Result<(AnyWindowHandle, Entity<Picker>)> {
    gpui_kit::open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(488.), px(438.)),
                cx,
            ))),
            window_min_size: Some(size(px(350.), px(240.))),
            titlebar: Some(TitlebarOptions {
                title: Some("DeskFacet · 快捷剪贴板".into()),
                ..Default::default()
            }),
            ..Default::default()
        },
        cx,
        |w, cx| {
            ui::watch_appearance(w);
            app::prepare_window(w);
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
    scroll: ScrollHandle,
    busy: bool,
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
        cx.on_release(|v, cx| {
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
            scroll: ScrollHandle::new(),
            busy: false,
        };
        view.refresh(true, cx);
        view
    }
    fn refresh(&mut self, reset: bool, cx: &mut Context<Self>) {
        let shelf = &cx.global::<Session>().shelf;
        let list = if self.starred {
            &shelf.favorites
        } else {
            &shelf.history
        };
        let query = self.search.read(cx).value().trim().to_lowercase();
        let follow_latest = !self.starred && self.selected == self.rows.first().map(|row| row.id);
        self.rows = list
            .iter()
            .filter(|entry| entry.matches(&query))
            .cloned()
            .collect();
        if reset || follow_latest || !self.rows.iter().any(|e| Some(e.id) == self.selected) {
            self.selected = self.rows.first().map(|e| e.id);
            self.scroll.set_offset(Point::default());
        }
        let removed: Vec<_> = self
            .thumbnails
            .extract_if(|id, _| shelf.get(*id).is_none())
            .collect();
        for (_, image) in removed {
            cx.defer(move |cx| cx.drop_image(image, None));
        }
        for e in &self.rows {
            if let Some(thumb) = &e.thumbnail {
                self.thumbnails
                    .entry(e.id)
                    .or_insert_with(|| app::texture(thumb));
            }
        }
        cx.notify();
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
    fn key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if key.modifiers.alt || key.modifiers.platform || key.modifiers.shift {
            return;
        }
        let len = self.rows.len();
        match key.key.as_str() {
            "escape" => w.remove_window(),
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
                self.scroll.scroll_to_item(index);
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
    fn row(&self, index: usize, entry: &Entry, cx: &Context<Self>) -> impl IntoElement + use<> {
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
        let thumb = self.thumbnails.get(&id);
        let mut row = div()
            .id(("clip", id))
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
                    .child(
                        div()
                            .id(("grip", id))
                            .cursor_grab()
                            .p_1()
                            .child(glyph("grip-vertical", 14.))
                            .on_drag(Drag(id), |drag, _, _, cx| cx.new(|_| Drag(drag.0))),
                    )
            })
            .child(
                div()
                    .id(("select", id))
                    .h_flex()
                    .items_center()
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .cursor_pointer()
                    .child(ui::detail(cx).w(px(18.)).text_center().child(if index < 9 {
                        (index + 1).to_string()
                    } else {
                        String::new()
                    }))
                    .child(
                        div()
                            .w(px(48.))
                            .h(px(32.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .map(|d| {
                                if let Some(image) = thumb {
                                    d.child(
                                        img(image.clone())
                                            .size_full()
                                            .object_fit(ObjectFit::Contain),
                                    )
                                } else {
                                    d.child(
                                        glyph("type", 15.).text_color(cx.theme().muted_foreground),
                                    )
                                }
                            }),
                    )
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
        row = row
            .child(
                Button::new(("copy", id))
                    .small()
                    .ghost()
                    .icon(glyph("copy", 14.))
                    .tooltip("仅复制")
                    .accessibility_label("仅复制")
                    .disabled(self.busy)
                    .on_click(cx.listener(move |v, _, w, cx| v.choose(id, false, w, cx))),
            )
            .child(
                Button::new(("star", id))
                    .small()
                    .ghost()
                    .selected(starred)
                    .icon(glyph("star", 14.).when(starred, |g| g.text_color(tint)))
                    .tooltip(if starred {
                        "移出常用"
                    } else {
                        "加入常用"
                    })
                    .accessibility_label("切换常用")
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
            );
        if !self.starred {
            row = row.child(
                Button::new(("delete", id))
                    .small()
                    .ghost()
                    .icon(glyph("trash", 14.))
                    .tooltip("删除历史条目")
                    .accessibility_label("删除历史条目")
                    .on_click(move |_, w, cx| {
                        edit(Edit::Delete(id), w, cx);
                    }),
            );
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
            "点击历史条目旁的星标，添加常用内容"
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
                    ),
            )
            .child(
                div()
                    .id("clips")
                    .flex_1()
                    .min_h_0()
                    .px_2()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .when(self.rows.is_empty(), |d| {
                        d.child(ui::detail(cx).mt_8().text_center().child(empty))
                    })
                    .children(
                        self.rows
                            .iter()
                            .enumerate()
                            .map(|(i, e)| self.row(i, e, cx)),
                    ),
            )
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
                    .child("Ctrl + 1–9")
                    .child(hint),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{Content, Session, Shelf, app, build};
    use gpui_kit::TestAppContext;
    #[gpui_kit::test]
    fn picker_uses_filtered_rows_keyboard_and_stable_selection(cx: &mut TestAppContext) {
        let (window, view) = cx.update(|cx| {
            gpui_kit::init(cx);
            app::init_test_runtime(cx);
            let mut shelf = Shelf::default();
            for text in ["中文 alpha", "beta", "ALPHA"] {
                shelf.record(Content::Text(text.into()));
            }
            shelf.favorites.push(shelf.history[2].clone());
            cx.set_global(Session {
                shelf,
                ..Default::default()
            });
            build(None, cx).unwrap()
        });
        cx.run_until_parked();
        cx.simulate_input(window, "alpha");
        cx.run_until_parked();
        cx.update(|cx| assert_eq!(view.read(cx).rows.len(), 2));
        cx.simulate_keystrokes(window, "down");
        cx.update(|cx| assert_eq!(view.read(cx).selected, Some(1)));
        cx.update(|cx| {
            cx.global_mut::<Session>()
                .shelf
                .record(Content::Text("next alpha".into()));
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
}
