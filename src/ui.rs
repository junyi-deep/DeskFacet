use gpui_kit::component::{ActiveTheme, Icon, Theme, ThemeMode};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::borrow::Cow;

gpui_kit::assets::icon_assets!(
    AppIcons,
    [
        ArrowUpRight,
        Asterisk,
        Bell,
        Braces,
        Calendar,
        Camera,
        ChevronsDown,
        Video,
        CaseSensitive,
        Circle,
        ClipboardList,
        ClipboardPaste,
        Copy,
        Star,
        Trash,
        Download,
        Diamond,
        Droplet,
        Eraser,
        ExternalLink,
        Eye,
        EyeOff,
        FolderClosed,
        Frame,
        GalleryVerticalEnd,
        Grid2x2,
        GripVertical,
        Highlighter,
        Image,
        Info,
        ListOrdered,
        MoveDiagonal2,
        Monitor,
        Minus,
        Plus,
        Pause,
        Moon,
        MousePointer2,
        MousePointerClick,
        Palette,
        Pencil,
        Pin,
        Play,
        Power,
        RectangleHorizontal,
        RefreshCw,
        Save,
        ScanText,
        Search,
        Settings2,
        Slash,
        Spline,
        Square,
        SquareTerminal,
        Stamp,
        Sun,
        TextWrap,
        Triangle,
        Type,
        X,
    ]
);

pub struct Assets;
impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        if path == "icons/pin-filled.svg" {
            return Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/pin-filled.svg"
            ))));
        }
        if let Some(bytes) = AppIcons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(AppIcons.list(path)?);
        if "icons/pin-filled.svg".starts_with(path) {
            paths.push("icons/pin-filled.svg".into());
        }
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

pub const BODY: f32 = 13.;
pub const DETAIL: f32 = 12.;
pub const HEADING: f32 = 21.;
pub const CONTROL_RADIUS: f32 = 6.;
pub const PANEL_RADIUS: f32 = 10.;
pub const LABEL_RADIUS: f32 = 4.;
pub const CAPTURE_SCRIM: u32 = 0x161c2880;
pub const IMAGE_HANDLE: u32 = 0xf4f8ff;
pub const IMAGE_LABEL: u32 = 0x202126f0;
pub const IMAGE_LABEL_TEXT: u32 = 0xf6f6f8;

mod palette;
pub(crate) use palette::palette;

pub fn compact(cx: &App) -> bool {
    cx.try_global::<crate::app::Runtime>()
        .is_some_and(|rt| rt.config.appearance.compact)
}

pub fn spacing(cx: &App, standard: f32, dense: f32) -> Pixels {
    px(if compact(cx) { dense } else { standard })
}

pub fn appear(id: impl Into<ElementId>, child: impl IntoElement, ms: u64, cx: &App) -> AnyElement {
    if cx.reduce_motion() {
        return child.into_any_element();
    }
    div()
        .size_full()
        .child(child)
        .with_animation(
            id,
            Animation::new(std::time::Duration::from_millis(ms))
                .with_easing(|t| 1. - (1. - t).powi(3)),
            |element, t| element.opacity(0.55 + 0.45 * t),
        )
        .into_any_element()
}

pub fn install_theme(preference: &str, cx: &mut App) {
    let prefs = cx
        .try_global::<crate::app::Runtime>()
        .map(|r| r.config.appearance.clone())
        .unwrap_or_default();
    cx.set_reduce_motion(prefs.reduce_motion);
    Theme::update(cx, |theme| {
        theme.light_theme = palette(&prefs, false).theme(ThemeMode::Light);
        theme.dark_theme = palette(&prefs, true).theme(ThemeMode::Dark);
        theme.motion.duration_fast = std::time::Duration::from_millis(100);
        theme.motion.duration_normal = std::time::Duration::from_millis(160);
        theme.motion.duration_slow = std::time::Duration::from_millis(200);
    });
    apply_theme(preference, cx);
}

pub fn apply_theme(preference: &str, cx: &mut App) {
    let appearance = match preference {
        "light" => Some(WindowAppearance::Light),
        "dark" => Some(WindowAppearance::Dark),
        _ => None,
    };
    cx.set_window_appearance(appearance);
    change_theme(appearance.unwrap_or_else(|| cx.window_appearance()), cx);
}

fn change_theme(mode: impl Into<ThemeMode>, cx: &mut App) {
    Theme::change(mode, None, cx);
    let prefs = cx
        .try_global::<crate::app::Runtime>()
        .map(|r| r.config.appearance.clone())
        .unwrap_or_default();
    // Theme-file selection colors are capped at 30% by GPUI Kit. The solid
    // text-selection token remains legible against highlighted code.
    Theme::update(cx, |theme| {
        let colors = palette(&prefs, theme.mode.is_dark());
        // The default theme loader applies an opacity to list highlights.
        theme.list_active = rgb(colors.selected).into();
        theme.sidebar_accent = rgb(colors.selected).into();
        theme.selection = rgb(if theme.mode.is_dark() {
            0x2e65ae
        } else {
            0x98c1ff
        })
        .into();
    });
}

pub fn watch_appearance(window: &Window) {
    window
        .observe_window_appearance(|_, cx| cx.defer(sync_system_theme))
        .detach();
}

pub fn sync_system_theme(cx: &mut App) {
    if cx
        .try_global::<crate::app::Runtime>()
        .is_some_and(|runtime| runtime.config.theme == "system")
    {
        let mode = ThemeMode::from(cx.window_appearance());
        if mode != cx.theme().mode {
            change_theme(mode, cx);
        }
    }
}

pub fn key_hint(key: &'static str, label: &'static str, cx: &App) -> Div {
    div()
        .flex()
        .flex_row()
        .gap_1()
        .items_center()
        .child(
            div()
                .px_1()
                .rounded(px(4.))
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().popover)
                .text_size(px(10.))
                .child(key),
        )
        .child(crate::ui::detail(cx).child(label))
}

pub fn panel(cx: &App) -> Div {
    div()
        .rounded(px(PANEL_RADIUS))
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().popover.opacity(0.97))
        .text_color(cx.theme().popover_foreground)
        .text_size(px(BODY))
        .line_height(px(19.))
}

pub(crate) fn glyph(name: &str, size: f32) -> Icon {
    Icon::default()
        .path(format!("icons/{name}.svg"))
        .size(px(size))
}
/// GPUI Kit's managed button tooltip covers the pointer. Keep the button as the
/// sole tab stop, and present the same hint when focus enters via the keyboard.
#[derive(IntoElement)]
struct FocusTip {
    child: AnyElement,
    label: SharedString,
}

impl RenderOnce for FocusTip {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = w.use_state(cx, |_, cx| cx.focus_handle()).read(cx).clone();
        let show = w.last_input_was_keyboard() && focus.contains_focused(w, cx);
        div()
            .relative()
            .track_focus(&focus)
            .tab_stop(false)
            .child(self.child)
            .when(show, |d| {
                d.child(deferred(
                    anchored()
                        .offset(point(px(0.), px(29.)))
                        .snap_to_window_with_margin(px(4.))
                        .child(image_label().px_2().py_1().child(self.label)),
                ))
            })
    }
}

pub fn tipped(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    child: impl IntoElement,
) -> impl IntoElement {
    let label = label.into();
    let hover = label.clone();
    div()
        .id(id)
        .flex_shrink_0()
        .tooltip(move |w, cx| {
            gpui_kit::component::tooltip::Tooltip::new(hover.clone()).build(w, cx)
        })
        .child(FocusTip {
            child: child.into_any_element(),
            label: label.clone(),
        })
}

pub fn detail(cx: &App) -> Div {
    div()
        .text_size(px(DETAIL))
        .line_height(px(17.))
        .text_color(cx.theme().muted_foreground)
}

pub fn image_label() -> Div {
    div()
        .rounded(px(LABEL_RADIUS))
        .bg(rgba(IMAGE_LABEL))
        .text_color(rgb(IMAGE_LABEL_TEXT))
        .text_size(px(DETAIL))
        .line_height(px(17.))
}

pub fn divider(cx: &App) -> Div {
    div().w(px(1.)).h(px(16.)).mx_1().bg(cx.theme().border)
}

pub fn shortcut(windows: &str, macos: &str) -> String {
    if cfg!(target_os = "macos") {
        macos.into()
    } else {
        format!("Ctrl+{windows}")
    }
}

pub fn hotkey_label(label: &str, binding: Option<&String>) -> String {
    match binding.filter(|key| !key.trim().is_empty()) {
        Some(key) => format!("{label}  {key}"),
        None => label.into(),
    }
}

pub fn notify(window: &mut Window, message: impl Into<SharedString>, error: bool, cx: &mut App) {
    use gpui_kit::component::{
        WindowExt,
        notification::{Notification, NotificationDelivery},
    };
    struct TransientNotice;
    let notice = if error {
        Notification::error(message)
    } else {
        Notification::info(message)
    };
    window.push_notification(
        notice
            .id::<TransientNotice>()
            .delivery(NotificationDelivery::InApp)
            .placement(Anchor::TopRight),
        cx,
    );
}
