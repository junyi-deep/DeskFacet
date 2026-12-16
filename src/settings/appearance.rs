use super::*;
use crate::ui::{self, tipped};
use snip_core::config::{Appearance, ColorScheme};

const SWATCHES: [(&str, u32); 5] = [
    ("品牌蓝", 0x225cce),
    ("翡翠绿", 0x006e60),
    ("紫罗兰", 0x7946ce),
    ("琥珀橙", 0xd2690a),
    ("石墨灰", 0x5b6472),
];

fn sample(mode: &str, prefs: &Appearance) -> Div {
    let pane = |dark| {
        let p = ui::palette(prefs, dark);
        div()
            .flex_1()
            .h_full()
            .h_flex()
            .overflow_hidden()
            .bg(rgb(p.background))
            .child(
                div()
                    .w_1_4()
                    .h_full()
                    .bg(rgb(p.sidebar))
                    .p_1()
                    .child(div().w_full().h(px(5.)).rounded_sm().bg(rgb(p.selected))),
            )
            .child(
                div()
                    .flex_1()
                    .v_flex()
                    .gap_1()
                    .p_2()
                    .child(div().w_1_2().h(px(4.)).rounded_full().bg(rgb(p.text)))
                    .child(
                        div()
                            .w_3_4()
                            .h(px(3.))
                            .rounded_full()
                            .bg(rgb(p.detail))
                            .opacity(0.55),
                    )
                    .child(div().w_1_3().h(px(6.)).rounded(px(2.)).bg(rgb(p.primary))),
            )
    };
    div()
        .w_full()
        .h(px(44.))
        .h_flex()
        .overflow_hidden()
        .rounded(px(5.))
        .when(mode != "dark", |d| d.child(pane(false)))
        .when(mode != "light", |d| d.child(pane(true)))
}

impl Settings {
    pub(super) fn set_accent(
        &mut self,
        color: Option<u32>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.appearance.accent = color.map(|value| format!("#{value:06X}"));
        let value = color.unwrap_or_else(|| ui::palette(&self.appearance, false).primary);
        self.accent_picker
            .update(cx, |picker, cx| picker.set_value(rgb(value), w, cx));
        self.save(cx);
    }

    pub(super) fn appearance_settings(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let modes = div().h_flex().gap_2().flex_wrap().children(
            [
                ("跟随系统", "system", "monitor"),
                ("浅色", "light", "sun"),
                ("深色", "dark", "moon"),
            ]
            .into_iter()
            .enumerate()
            .map(|(index, (label, mode, icon))| {
                tipped(
                    ("appearance-mode", index),
                    format!("切换为{label}模式"),
                    Button::new(mode)
                        .w(px(125.))
                        .h(px(79.))
                        .px_2()
                        .py_1()
                        .accessibility_label(label)
                        .selected(self.theme == mode)
                        .border_color(if self.theme == mode {
                            cx.theme().primary
                        } else {
                            cx.theme().border
                        })
                        .child(
                            div()
                                .v_flex()
                                .w_full()
                                .items_center()
                                .gap_1()
                                .child(sample(mode, &self.appearance))
                                .child(
                                    div()
                                        .h_flex()
                                        .items_center()
                                        .gap_1()
                                        .child(glyph(icon, 12.))
                                        .child(label),
                                ),
                        )
                        .on_click(cx.listener(move |v, _, _, cx| {
                            v.theme = mode.into();
                            v.save(cx);
                        })),
                )
            }),
        );
        let palettes = div().h_flex().gap_1().children(
            [
                (ColorScheme::Silver, "银灰蓝"),
                (ColorScheme::Jade, "暖白翡翠绿"),
            ]
            .into_iter()
            .enumerate()
            .map(|(index, (scheme, label))| {
                let base = ui::palette(
                    &Appearance {
                        scheme,
                        ..Default::default()
                    },
                    cx.theme().is_dark(),
                );
                tipped(
                    ("scheme-tip", index),
                    format!("使用{label}配色"),
                    Button::new(label)
                        .small()
                        .debug_selector(move || format!("appearance-scheme-{scheme:?}"))
                        .selected(self.appearance.scheme == scheme)
                        .when(self.appearance.scheme == scheme, |b| {
                            b.text_color(cx.theme().primary)
                                .border_color(cx.theme().primary.opacity(0.45))
                        })
                        .accessibility_label(label)
                        .child(
                            div()
                                .h_flex()
                                .gap_1()
                                .items_center()
                                .child(div().size(px(10.)).rounded_full().bg(rgb(base.primary)))
                                .child(label),
                        )
                        .on_click(cx.listener(move |v, _, w, cx| {
                            v.appearance.scheme = scheme;
                            v.set_accent(v.appearance.accent_rgb(), w, cx);
                        })),
                )
            }),
        );
        let swatches =
            div()
                .h_flex()
                .gap_1()
                .items_center()
                .children(
                    SWATCHES
                        .into_iter()
                        .enumerate()
                        .map(|(index, (label, value))| {
                            let active = self.appearance.accent_rgb() == Some(value);
                            tipped(
                                ("accent-tip", index),
                                format!("强调色 · {label}"),
                                Button::new(("accent", index))
                                    .ghost()
                                    .small()
                                    .size(px(26.))
                                    .p_0()
                                    .rounded(px(13.))
                                    .accessibility_label(label)
                                    .selected(active)
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .size(px(17.))
                                            .rounded_full()
                                            .bg(rgb(value))
                                            .when(active, |d| {
                                                d.border_2().border_color(cx.theme().foreground)
                                            }),
                                    )
                                    .on_click(cx.listener(move |v, _, w, cx| {
                                        v.set_accent(Some(value), w, cx)
                                    })),
                            )
                        }),
                )
                .child(tipped(
                    "custom-accent-tip",
                    "选择自定义强调色，可输入十六进制色值",
                    div().w(px(86.)).child(
                        ColorPicker::new(&self.accent_picker)
                            .small()
                            .accessibility_label("自定义强调色")
                            .label("自定义"),
                    ),
                ))
                .child(
                    Button::new("default-accent")
                        .debug_selector(|| "reset-accent".into())
                        .small()
                        .ghost()
                        .label("默认")
                        .disabled(self.appearance.accent.is_none())
                        .on_click(cx.listener(|v, _, w, cx| v.set_accent(None, w, cx))),
                );
        let density =
            div()
                .h_flex()
                .gap_1()
                .children(
                    [(false, "标准"), (true, "紧凑")]
                        .into_iter()
                        .map(|(compact, label)| {
                            Button::new(label)
                                .small()
                                .label(label)
                                .debug_selector(move || format!("appearance-compact-{compact:?}"))
                                .selected(self.appearance.compact == compact)
                                .when(self.appearance.compact == compact, |b| {
                                    b.text_color(cx.theme().primary)
                                        .border_color(cx.theme().primary.opacity(0.45))
                                })
                                .on_click(cx.listener(move |v, _, _, cx| {
                                    v.appearance.compact = compact;
                                    v.save(cx);
                                }))
                        }),
                );
        let motion = div().h_flex().gap_1().children(
            [(false, "开启"), (true, "减少动态效果")]
                .into_iter()
                .map(|(reduce, label)| {
                    Button::new(label)
                        .small()
                        .label(label)
                        .debug_selector(move || format!("appearance-reduce_motion-{reduce:?}"))
                        .selected(self.appearance.reduce_motion == reduce)
                        .when(self.appearance.reduce_motion == reduce, |b| {
                            b.text_color(cx.theme().primary)
                                .border_color(cx.theme().primary.opacity(0.45))
                        })
                        .on_click(cx.listener(move |v, _, _, cx| {
                            v.appearance.reduce_motion = reduce;
                            v.save(cx);
                        }))
                }),
        );
        div()
            .v_flex()
            .gap_1()
            .child(modes)
            .child(row("主题配色", "", palettes))
            .child(row("强调色", "自动适配深浅背景", swatches))
            .child(row("界面密度", "", density))
            .child(row("界面动画", "不影响录制、GIF 和鼠标特效", motion))
    }
}
