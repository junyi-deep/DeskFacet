use super::{BODY, CONTROL_RADIUS, PANEL_RADIUS};
use gpui_kit::{
    SharedString,
    component::{ThemeConfig, ThemeConfigColors, ThemeMode},
};
use snip_core::config::{Appearance, ColorScheme};
use std::rc::Rc;

#[derive(Clone, Copy)]
pub(crate) struct Palette {
    pub(crate) background: u32,
    pub(crate) sidebar: u32,
    pub(crate) surface: u32,
    pub(crate) text: u32,
    pub(crate) detail: u32,
    pub(crate) border: u32,
    input: u32,
    hover: u32,
    pub(crate) selected: u32,
    pub(crate) primary: u32,
    on_primary: u32,
    primary_hover: u32,
    primary_active: u32,
    danger_text: u32,
}

const SILVER_LIGHT: Palette = Palette {
    background: 0xffffff,
    sidebar: 0xf5f5f7,
    surface: 0xffffff,
    text: 0x1c1d21,
    detail: 0x62666e,
    border: 0xe6e7ea,
    input: 0xbdc1c9,
    hover: 0xf4f5f7,
    selected: 0xeaf1ff,
    primary: 0x225cce,
    on_primary: 0xffffff,
    primary_hover: 0x1d52bc,
    primary_active: 0x1746a5,
    danger_text: 0x9e293d,
};

const SILVER_DARK: Palette = Palette {
    background: 0x1c1c1f,
    sidebar: 0x171719,
    surface: 0x252528,
    text: 0xf2f2f4,
    detail: 0xa5a6ae,
    border: 0x36363b,
    input: 0x606169,
    hover: 0x29292e,
    selected: 0x293754,
    primary: 0x8bb2ff,
    on_primary: 0x101c34,
    primary_hover: 0xa4c3ff,
    primary_active: 0x78a6fe,
    danger_text: 0xff97a4,
};

const JADE_LIGHT: Palette = Palette {
    background: 0xfaf9f6,
    sidebar: 0xf0efeb,
    surface: 0xffffff,
    text: 0x222623,
    detail: 0x60655f,
    border: 0xe3e3dc,
    input: 0xa3a79e,
    hover: 0xefefea,
    selected: 0xdcefe9,
    primary: 0x006e60,
    on_primary: 0xffffff,
    primary_hover: 0x006456,
    primary_active: 0x004a41,
    danger_text: 0x9e293d,
};

const JADE_DARK: Palette = Palette {
    background: 0x191c1b,
    sidebar: 0x141716,
    surface: 0x222624,
    text: 0xeceeeb,
    detail: 0xa1ada7,
    border: 0x343b37,
    input: 0x656f69,
    hover: 0x282f2b,
    selected: 0x203f39,
    primary: 0x64d2bd,
    on_primary: 0x10251f,
    primary_hover: 0x80e3cd,
    primary_active: 0x56c5b2,
    danger_text: 0xff97a4,
};

fn mix(a: u32, b: u32, amount: f32) -> u32 {
    [16, 8, 0].into_iter().fold(0, |rgb, shift| {
        let x = ((a >> shift) & 255u32) as f32;
        let y = ((b >> shift) & 255u32) as f32;
        rgb | (((x + (y - x) * amount).round() as u32) << shift)
    })
}

fn luminance(rgb: u32) -> f32 {
    let channel = |n: u32| {
        let v = ((rgb >> n) & 255) as f32 / 255.;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

pub(crate) fn palette(prefs: &Appearance, dark: bool) -> Palette {
    let mut base = match (prefs.scheme, dark) {
        (ColorScheme::Silver, false) => SILVER_LIGHT,
        (ColorScheme::Silver, true) => SILVER_DARK,
        (ColorScheme::Jade, false) => JADE_LIGHT,
        (ColorScheme::Jade, true) => JADE_DARK,
    };
    let Some(seed) = prefs.accent_rgb() else {
        return base;
    };
    // Derive both modes from the saved color, never from a previously adjusted shade.
    // Keep labels readable even for a near-white or near-black user swatch.
    let toward = if dark { 0xffffff } else { 0 };
    for step in 0..=64 {
        let accent = mix(seed, toward, step as f32 / 64.);
        let l = luminance(accent);
        if (dark && l >= 0.42) || (!dark && l <= 0.128) {
            base.primary = accent;
            break;
        }
    }
    base.on_primary = if dark { 0x101215 } else { 0xffffff };
    base.primary_hover = mix(base.primary, toward, 0.10);
    base.primary_active = mix(base.primary, toward, 0.18);
    base.selected = mix(
        base.background,
        base.primary,
        if dark { 0.16 } else { 0.09 },
    );
    base
}

impl Palette {
    pub(super) fn theme(&self, mode: ThemeMode) -> Rc<ThemeConfig> {
        let color = |value: u32| Some(SharedString::from(format!("#{value:06x}")));
        let mut colors = ThemeConfigColors::default();
        macro_rules! assign {
            ($($key:ident: $value:expr),* $(,)?) => { $(colors.$key = $value;)* };
        }
        assign! {
            background: color(self.background),
            foreground: color(self.text),
            popover: color(self.surface),
            popover_foreground: color(self.text),
            muted: color(self.hover),
            muted_foreground: color(self.detail),
            sidebar: color(self.sidebar),
            sidebar_foreground: color(self.text),
            sidebar_border: color(self.border),
            sidebar_accent: color(self.selected),
            sidebar_accent_foreground: color(self.text),
            border: color(self.border),
            danger: color(self.danger_text),
            input: color(self.input),
            ring: color(self.primary),
            button: color(self.surface),
            button_foreground: color(self.text),
            button_hover: color(self.hover),
            button_active: color(self.selected),
            primary: color(self.primary),
            primary_foreground: color(self.on_primary),
            primary_hover: color(self.primary_hover),
            primary_active: color(self.primary_active),
            secondary: color(self.surface),
            secondary_foreground: color(self.text),
            secondary_hover: color(self.hover),
            secondary_active: color(self.selected),
            accent: color(self.hover),
            accent_foreground: color(self.text),
            list_hover: color(self.hover),
            list_active: color(self.selected),
            progress_bar: color(self.primary),
            link: color(self.primary),
            link_hover: color(self.primary_hover),
            link_active: color(self.primary_active),
            switch: color(self.input),
        }
        Rc::new(ThemeConfig {
            name: if mode.is_dark() {
                "DeskFacet Dark"
            } else {
                "DeskFacet Light"
            }
            .into(),
            mode,
            font_size: Some(BODY),
            radius: Some(CONTROL_RADIUS as usize),
            radius_lg: Some(PANEL_RADIUS as usize),
            shadow: Some(false),
            colors,
            ..Default::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn contrast(a: u32, b: u32) -> f32 {
        let (x, y) = (luminance(a), luminance(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }
    #[test]
    fn both_schemes_preserve_contrast_across_custom_accents() {
        for scheme in [ColorScheme::Silver, ColorScheme::Jade] {
            for dark in [false, true] {
                for accent in [
                    None,
                    Some("#FFFFFF"),
                    Some("#000000"),
                    Some("#777777"),
                    Some("#06ff00"),
                    Some("#ff0055"),
                    Some("#2113F2"),
                ] {
                    let prefs = Appearance {
                        scheme,
                        accent: accent.map(str::to_owned),
                        ..Default::default()
                    };
                    let p = palette(&prefs, dark);
                    for (a, b) in [
                        (p.text, p.background),
                        (p.detail, p.background),
                        (p.primary, p.on_primary),
                        (p.primary, p.selected),
                        (p.text, p.selected),
                    ] {
                        assert!(
                            contrast(a, b) >= 4.5,
                            "{scheme:?} dark={dark} {accent:?} {a:06x} / {b:06x}"
                        );
                    }
                }
            }
        }
    }
}
