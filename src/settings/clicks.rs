use super::*;
use snip_core::clicks::{Button as Effect, ClickConfig, Style as EffectStyle};
use std::time::Instant;

const BUTTONS: [&str; 3] = ["左键", "右键", "中键"];
const STYLES: [(EffectStyle, &str); 8] = [
    (EffectStyle::Ring, "扩散光环"),
    (EffectStyle::Ripple, "水波涟漪"),
    (EffectStyle::Particles, "粒子绽放"),
    (EffectStyle::Focus, "十字聚焦"),
    (EffectStyle::Pulse, "柔光脉冲"),
    (EffectStyle::Fireworks, "烟花"),
    (EffectStyle::Heart, "爱心"),
    (EffectStyle::Star, "星星"),
];

pub(super) struct ClickEditor {
    pub(super) config: ClickConfig,
    selected: usize,
    colors: [Entity<ColorPickerState>; 3],
    sliders: [[Entity<SliderState>; 4]; 3],
    preview: Option<Instant>,
}

fn parameters(b: &Effect) -> [(f32, f32, f32, f32); 4] {
    [
        (20., 160., 2., b.diameter as f32),
        (1., 10., 1., b.thickness as f32),
        (200., 2000., 50., b.duration_ms as f32),
        (5., 100., 1., b.opacity as f32),
    ]
}

impl ClickEditor {
    pub(super) fn new(
        config: ClickConfig,
        w: &mut Window,
        cx: &mut Context<Settings>,
        subscriptions: &mut Vec<Subscription>,
    ) -> Self {
        let colors = config.buttons.each_ref().map(|button| {
            cx.new(|cx| {
                ColorPickerState::new(w, cx)
                    .default_value(rgba(parse_color(&button.color).unwrap_or(0x1688ffff)))
            })
        });
        let sliders = config.buttons.each_ref().map(|b| {
            parameters(b).map(|(min, max, step, value)| {
                cx.new(|_| {
                    // Setting a bound clamps immediately. Duration starts above the default max of 100.
                    SliderState::new()
                        .max(max)
                        .min(min)
                        .step(step)
                        .default_value(value)
                })
            })
        });
        for (i, color) in colors.iter().enumerate() {
            subscriptions.push(cx.subscribe(
                color,
                move |v, picker, event: &ColorPickerEvent, cx| {
                    if matches!(event, ColorPickerEvent::Change(_)) {
                        v.clicks.config.buttons[i].color = picker_hex(&picker, cx);
                        v.clicks.preview = Some(Instant::now());
                        v.schedule_save(cx);
                    }
                },
            ));
            for (param, slider) in sliders[i].iter().enumerate() {
                subscriptions.push(cx.subscribe(slider, move |v, _, event: &SliderEvent, cx| {
                    if let SliderEvent::Change(SliderValue::Single(value)) = event {
                        let button = &mut v.clicks.config.buttons[i];
                        match param {
                            0 => button.diameter = value.round() as u16,
                            1 => button.thickness = value.round() as u8,
                            2 => button.duration_ms = value.round() as u16,
                            _ => button.opacity = value.round() as u8,
                        }
                        v.clicks.preview = Some(Instant::now());
                        v.schedule_save(cx);
                    }
                }));
            }
        }
        Self {
            config,
            selected: 0,
            colors,
            sliders,
            preview: None,
        }
    }

    fn reset_selected(&mut self, w: &mut Window, cx: &mut App) {
        let index = self.selected;
        let button = ClickConfig::default().buttons[index].clone();
        for (slider, (_, _, _, value)) in self.sliders[index].iter().zip(parameters(&button)) {
            slider.update(cx, |s, cx| s.set_value(value, w, cx));
        }
        self.colors[index].update(cx, |picker, cx| {
            picker.set_value(rgba(parse_color(&button.color).unwrap()), w, cx)
        });
        self.config.buttons[index] = button;
        self.preview = Some(Instant::now());
    }
}

fn sample(button: Effect, t: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, w, _| {
            crate::click_effects::paint(&button, t, bounds.center(), w);
        },
    )
    .size_full()
}

fn option(mut button: Effect, style: EffectStyle, label: &'static str) -> Div {
    button.diameter = 20;
    button.thickness = 2;
    button.opacity = 100;
    button.style = style;
    div()
        .h_flex()
        .gap_2()
        .items_center()
        .w(px(112.))
        .child(div().size(px(22.)).child(sample(button, 0.34)))
        .child(label)
}

impl Settings {
    fn click_style(&self, cx: &Context<Self>) -> impl IntoElement {
        use menu::{DropdownMenu, PopupMenuItem};
        let i = self.clicks.selected;
        let button = self.clicks.config.buttons[i].clone();
        let selected = button.style;
        let label = STYLES
            .iter()
            .find(|(style, _)| *style == selected)
            .unwrap()
            .1;
        let settings = cx.entity().downgrade();
        crate::ui::tipped(
            "click-style-tip",
            "选择点击特效样式",
            Button::new("click-style")
                .small()
                .child(option(button.clone(), selected, label))
                .child(glyph("chevron-down", 12.))
                .accessibility_label(format!("{}特效样式，当前为{label}", BUTTONS[i]))
                .dropdown_menu(move |menu, _, _| {
                    let mut menu = menu.check_side(Side::Right);
                    for (style, name) in STYLES {
                        let settings = settings.clone();
                        let effect = button.clone();
                        menu = menu.item(
                            PopupMenuItem::element(move |_, _| option(effect.clone(), style, name))
                                .checked(style == selected)
                                .on_click(move |_, _, cx| {
                                    let _ = settings.update(cx, |v, cx| {
                                        v.clicks.config.buttons[i].style = style;
                                        v.clicks.preview = Some(Instant::now());
                                        v.save(cx);
                                    });
                                }),
                        );
                    }
                    menu
                }),
        )
    }

    pub(super) fn gif_click_switch(&self, cx: &Context<Self>) -> impl IntoElement {
        row(
            "录入鼠标点击特效",
            "开启鼠标点击特效后生效，与鼠标指针显示无关",
            Switch::new("click-gif")
                .accessibility_label("录入鼠标点击特效")
                .checked(self.clicks.config.in_gif)
                .on_click(cx.listener(|v, on, _, cx| {
                    v.clicks.config.in_gif = *on;
                    v.save(cx);
                })),
        )
    }

    pub(super) fn click_settings(&self, w: &Window, cx: &Context<Self>) -> AnyElement {
        let i = self.clicks.selected;
        let button = &self.clicks.config.buttons[i];
        let mut tabs = div().h_flex().gap_1();
        for (index, name) in BUTTONS.into_iter().enumerate() {
            let b = &self.clicks.config.buttons[index];
            tabs = tabs.child(
                Button::new(("click-button", index))
                    .small()
                    .selected(i == index)
                    .child(
                        div()
                            .size(px(9.))
                            .rounded_full()
                            .bg(rgba(parse_color(&b.color).unwrap_or(0x1688ffff))),
                    )
                    .label(if b.enabled {
                        name.to_owned()
                    } else {
                        format!("{name} · 关")
                    })
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.clicks.selected = index;
                        v.clicks.preview = Some(Instant::now());
                        cx.notify();
                    })),
            );
        }
        let progress = self
            .clicks
            .preview
            .map(|start| start.elapsed().as_secs_f32() * 1000. / button.duration_ms as f32);
        let t = progress.unwrap_or(0.32);
        if progress.is_some() && t < 1. {
            w.request_animation_frame();
        }
        let preview = div()
            .id("click-preview")
            .relative()
            .flex_shrink_0()
            .w(px(180.))
            .h(px(180.))
            .rounded_lg()
            .overflow_hidden()
            .cursor_pointer()
            .bg(cx.theme().muted)
            .border_1()
            .border_color(cx.theme().border)
            .aria_label(format!("单击预览{}特效", BUTTONS[i]))
            .on_click(cx.listener(|v, _, _, cx| {
                v.clicks.preview = Some(Instant::now());
                cx.notify();
            }))
            .child(sample(button.clone(), t))
            .child(
                div()
                    .absolute()
                    .left(px(87.))
                    .top(px(87.))
                    .child(glyph("mouse-pointer-2", 16.)),
            );
        let mut controls = div()
            .v_flex()
            .flex_1()
            .min_w_0()
            .child(row("特效样式", "", self.click_style(cx)))
            .child(row(
                "颜色",
                "",
                crate::ui::tipped(
                    "click-color-tip",
                    "更改点击特效颜色",
                    ColorPicker::new(&self.clicks.colors[i])
                        .accessibility_label("点击特效颜色")
                        .label(button.color.clone()),
                ),
            ));
        for (slider, (title, value)) in self.clicks.sliders[i].iter().zip([
            ("大小", format!("{} px", button.diameter)),
            ("粗细", format!("{} px", button.thickness)),
            ("持续时间", format!("{} ms", button.duration_ms)),
            ("不透明度", format!("{}%", button.opacity)),
        ]) {
            controls = controls.child(row(title, "", tracking_slider(slider, title, value)));
        }
        div()
            .v_flex()
            .gap_2()
            .flex_shrink_0()
            .child(row(
                "启用鼠标点击特效",
                "每次按下播放一次，按住或拖动不会重复触发",
                Switch::new("click-enabled")
                    .accessibility_label("启用鼠标点击特效")
                    .checked(cx.global::<Runtime>().config.clicks.enabled)
                    .on_click(|_, _, cx| app::command(cx, Command::ClickEffects)),
            ))
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .child(tabs)
                    .child(
                        div()
                            .h_flex()
                            .gap_2()
                            .items_center()
                            .child(format!("启用{}", BUTTONS[i]))
                            .child(
                                Switch::new("click-this-button")
                                    .accessibility_label(format!("启用{}特效", BUTTONS[i]))
                                    .checked(button.enabled)
                                    .on_click(cx.listener(move |v, on, _, cx| {
                                        v.clicks.config.buttons[i].enabled = *on;
                                        v.save(cx);
                                    })),
                            ),
                    ),
            )
            .child(
                div().h_flex().items_center().gap_5().child(controls).child(
                    div()
                        .v_flex()
                        .items_center()
                        .gap_1()
                        .child(preview)
                        .child(crate::ui::detail(cx).child(format!("单击预览{}特效", BUTTONS[i])))
                        .child(
                            Button::new("click-reset")
                                .small()
                                .ghost()
                                .label("恢复此键默认设置")
                                .on_click(cx.listener(|v, _, w, cx| {
                                    v.clicks.reset_selected(w, cx);
                                    v.save(cx);
                                })),
                        ),
                ),
            )
            .child(self.gif_click_switch(cx))
            .when(cfg!(target_os = "windows"), |d| {
                d.child(row(
                    "在录屏和屏幕共享中显示",
                    "DeskFacet 截图和长截图始终排除点击特效",
                    Switch::new("click-share")
                        .accessibility_label("在录屏和屏幕共享中显示点击特效")
                        .checked(self.clicks.config.show_in_capture)
                        .on_click(cx.listener(|v, on, _, cx| {
                            v.clicks.config.show_in_capture = *on;
                            v.save(cx);
                        })),
                ))
            })
            .into_any_element()
    }
}
