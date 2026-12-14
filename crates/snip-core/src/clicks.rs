//! Click animations are anchored at the press, never at the current cursor.
use crate::geometry::{DisplayMap, Point, Rect};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::VecDeque, f32::consts::TAU, time::Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    Ring,
    Ripple,
    Particles,
    Focus,
    Pulse,
    Fireworks,
    Heart,
    Star,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Button {
    pub enabled: bool,
    pub style: Style,
    pub color: String,
    pub diameter: u16,
    pub thickness: u8,
    pub duration_ms: u16,
    pub opacity: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClickConfig {
    pub enabled: bool,
    pub in_gif: bool,
    pub show_in_capture: bool,
    /// Native button numbers: left, right, middle.
    pub buttons: [Button; 3],
}

impl Default for ClickConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            in_gif: true,
            show_in_capture: true,
            buttons: ["#1688FF", "#F04456", "#18B87C"].map(|color| Button {
                enabled: true,
                style: Style::Ring,
                color: color.into(),
                diameter: 60,
                thickness: 3,
                duration_ms: 450,
                opacity: 85,
            }),
        }
    }
}
impl ClickConfig {
    pub fn validate(&self) -> Result<()> {
        for button in &self.buttons {
            ensure!(
                (20..=160).contains(&button.diameter)
                    && (1..=10).contains(&button.thickness)
                    && (200..=2000).contains(&button.duration_ms)
                    && (5..=100).contains(&button.opacity),
                "鼠标点击特效参数超出范围"
            );
            ensure!(
                crate::ime::parse_color(&button.color).is_ok(),
                "鼠标点击特效颜色无效"
            );
        }
        Ok(())
    }
    pub fn effect(&self, index: usize) -> Option<&Button> {
        self.buttons
            .get(index)
            .filter(|b| self.enabled && b.enabled)
    }
}

#[derive(Clone)]
pub struct Click {
    pub position: Point,
    pub button: Button,
    pub start: Instant,
}
impl Click {
    pub fn progress(&self, now: Instant) -> f32 {
        now.saturating_duration_since(self.start).as_secs_f32() * 1000.
            / self.button.duration_ms as f32
    }
}
#[derive(Default, Clone)]
pub struct Animation(VecDeque<Click>);
impl Animation {
    pub fn push(&mut self, click: Click) {
        if self.0.len() >= 32 {
            self.0.pop_front();
        }
        self.0.push_back(click);
    }
    pub fn expire(&mut self, now: Instant) {
        self.0.retain(|c| c.progress(now) < 1.);
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn iter(&self) -> impl Iterator<Item = &Click> {
        self.0.iter()
    }
}

/// A zero stroke means a filled disk. All coordinates are local to the press.
pub enum Shape {
    Circle(Point, f32, f32),
    Polygon(Vec<Point>),
}

impl Button {
    pub fn paint(&self, t: f32, mut draw: impl FnMut(Shape, [u8; 4])) {
        if !(0.0..1.).contains(&t) {
            return;
        }
        let [r, g, b, a] = crate::ime::parse_color(&self.color)
            .unwrap_or(0x1688ffff)
            .to_be_bytes();
        let opacity = self.opacity as f32 * 0.01 * a as f32;
        let mut shape = |s, alpha: f32| draw(s, [r, g, b, (alpha * opacity).round() as u8]);
        let radius = self.diameter as f32 / 2.;
        let width = (self.thickness as f32).min(radius * 0.6);
        let out = 1. - (1. - t).powi(3);
        let fade = 1. - t * t;
        let center = Point::default();
        let polar = |angle: f32, d: f32| Point::new(angle.cos() * d, angle.sin() * d);
        match self.style {
            Style::Ring | Style::Ripple => {
                let count = if self.style == Style::Ring { 1 } else { 3 };
                for index in 0..count {
                    let delay = index as f32 * 0.18;
                    if t < delay {
                        continue;
                    }
                    let phase = (t - delay) / (1. - delay);
                    let size = radius * (1. - 0.82 * (1. - phase).powi(2));
                    let alpha = (1. - phase * phase) * (1. - index as f32 * 0.18);
                    if index == 0 {
                        shape(Shape::Circle(center, size, 0.), alpha * 0.14 * (1. - phase));
                    }
                    shape(
                        Shape::Circle(center, size, (width * (1. - phase * 0.55)).min(size)),
                        alpha,
                    );
                }
            }
            Style::Pulse => {
                let extent = radius * (0.25 + 0.75 * out);
                for i in (1..=14).rev() {
                    shape(
                        Shape::Circle(center, extent * i as f32 / 14., 0.),
                        fade * (0.055 + width * 0.018),
                    );
                }
            }
            Style::Focus | Style::Fireworks => {
                let focus = self.style == Style::Focus;
                let n = if focus { 4 } else { 16 };
                for i in 0..n {
                    let angle = i as f32 * TAU / n as f32;
                    let end = if focus {
                        radius * (1. - 0.62 * out)
                    } else {
                        radius * (0.16 + 0.81 * out) * if i % 2 == 0 { 1. } else { 0.72 }
                    };
                    let start = if focus {
                        end - radius * 0.28
                    } else {
                        end * (0.3 + 0.67 * t)
                    };
                    let half = width * if focus { 0.5 } else { 0.28 } * (1. - 0.5 * t);
                    let drop = if focus { 0. } else { radius * 0.2 * t * t };
                    let vertex = |distance, offset| {
                        let p = polar(angle, distance);
                        Point::new(
                            p.x - angle.sin() * offset,
                            p.y + angle.cos() * offset + drop,
                        )
                    };
                    shape(
                        Shape::Polygon(vec![
                            vertex(start, -half),
                            vertex(end, -half),
                            vertex(end, half),
                            vertex(start, half),
                        ]),
                        fade,
                    );
                    if !focus {
                        shape(Shape::Circle(vertex(end, 0.), half * 1.45, 0.), fade);
                    }
                }
                if focus {
                    shape(Shape::Circle(center, width * 0.68, 0.), fade);
                }
            }
            Style::Particles => {
                for i in 0..14 {
                    let angle = i as f32 * 2.399_963;
                    let factor = 0.53 + 0.42 * ((i * 7) % 11) as f32 / 10.;
                    let mut p = polar(angle, radius * factor * (0.13 + 0.87 * out));
                    p.y += radius * 0.22 * t * t;
                    shape(
                        Shape::Circle(p, (width + 1.) * factor * (1. - t * 0.7), 0.),
                        fade,
                    );
                }
            }
            Style::Heart | Style::Star => {
                let heart = self.style == Style::Heart;
                let count = if heart { 48 } else { 10 };
                let extent = radius * (0.22 + 0.54 * out) * (1. + 0.14 * (t * TAU).sin());
                let mut points = Vec::with_capacity(count);
                for i in 0..count {
                    let a = i as f32 * TAU / count as f32;
                    let mut p = if heart {
                        Point::new(
                            a.sin().powi(3) * extent,
                            -(13. * a.cos()
                                - 5. * (2. * a).cos()
                                - 2. * (3. * a).cos()
                                - (4. * a).cos()
                                + 2.)
                                * extent
                                / 16.,
                        )
                    } else {
                        polar(
                            a - TAU / 4. + t * 0.8,
                            extent * if i % 2 == 0 { 1. } else { 0.43 },
                        )
                    };
                    p.y -= radius * 0.22 * t;
                    points.push(p);
                }
                shape(Shape::Polygon(points), fade);
                for i in 0..6 {
                    let p = polar(i as f32 * TAU / 6. + 0.2, radius * (0.35 + 0.65 * out));
                    shape(
                        Shape::Circle(p, width * 0.53, 0.),
                        (t * std::f32::consts::PI).sin(),
                    );
                }
            }
        }
    }
}

/// Composite only the selected region, before the recorder downsizes it.
pub fn composite(
    image: &mut image::RgbaImage,
    clicks: &Animation,
    now: Instant,
    map: DisplayMap,
    rect: Rect,
    scale: f32,
) {
    use tiny_skia::{FillRule, Paint, PathBuilder, PixmapMut, Stroke, Transform};
    let (x, y, _, _) = rect.pixel_bounds(map.pixel_width, map.pixel_height);
    let (w, h) = image.dimensions();
    let Some(mut pixmap) = PixmapMut::from_bytes(image.as_mut(), w, h) else {
        return;
    };
    for click in clicks.iter() {
        let p = map.to_image(click.position);
        if !rect.contains(p) {
            continue;
        }
        let transform =
            Transform::from_scale(scale, scale).post_translate(p.x - x as f32, p.y - y as f32);
        click
            .button
            .paint(click.progress(now), |shape, [r, g, b, a]| {
                let mut paint = Paint::default();
                paint.set_color_rgba8(r, g, b, a);
                let (path, stroke) = match shape {
                    Shape::Circle(c, r, w) => (PathBuilder::from_circle(c.x, c.y, r - w * 0.5), w),
                    Shape::Polygon(points) => {
                        let mut path = PathBuilder::new();
                        path.move_to(points[0].x, points[0].y);
                        for p in &points[1..] {
                            path.line_to(p.x, p.y);
                        }
                        path.close();
                        (path.finish(), 0.)
                    }
                };
                if let Some(path) = path {
                    if stroke > 0. {
                        pixmap.stroke_path(
                            &path,
                            &paint,
                            &Stroke {
                                width: stroke,
                                ..Default::default()
                            },
                            transform,
                            None,
                        );
                    } else {
                        pixmap.fill_path(&path, &paint, FillRule::Winding, transform, None);
                    }
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config::{Config, GifConfig},
        recording::{RecordingControl, record_gif},
    };
    use std::{sync::mpsc, time::Duration};

    #[test]
    fn upgrade_defaults_and_independent_buttons() {
        let mut config: Config = toml::from_str("version = 1").unwrap();
        assert!(!config.clicks.enabled);
        assert!(config.clicks.effect(0).is_none());
        config.clicks.enabled = true;
        config.clicks.buttons[1].enabled = false;
        config.clicks.buttons[2].style = Style::Heart;
        config.clicks.buttons[2].color = "#F89CCB".into();
        config.clicks.buttons[2].duration_ms = 1700;
        let loaded: Config = toml::from_str(&toml::to_string(&config).unwrap()).unwrap();
        assert_eq!(loaded.clicks, config.clicks);
        assert_eq!(
            loaded.clicks.effect(0),
            Some(&ClickConfig::default().buttons[0])
        );
        assert!(loaded.clicks.effect(1).is_none());
        assert_eq!(loaded.clicks.effect(2).unwrap().style, Style::Heart);
        assert!(loaded.clicks.effect(3).is_none());
        config.clicks.buttons[2].opacity = 101;
        assert!(config.validate().is_err());
        config.clicks.buttons[2].opacity = 85;
        config.clicks.buttons[2].color = "bogus".into();
        assert!(config.validate().is_err());
    }

    #[test]
    fn rapid_presses_overlap_and_expire_independently() {
        let mut animation = Animation::default();
        let start = Instant::now();
        let mut button = ClickConfig::default().buttons[0].clone();
        for i in 0..40 {
            button.duration_ms = if i % 2 == 0 { 200 } else { 600 };
            animation.push(Click {
                position: Point::new(i as f32, 0.),
                button: button.clone(),
                start,
            });
        }
        assert_eq!(animation.iter().count(), 32);
        animation.expire(start + Duration::from_millis(300));
        assert_eq!(animation.iter().count(), 16);
        animation.expire(start + Duration::from_millis(600));
        assert!(animation.is_empty());
    }

    fn sample(style: Style, elapsed: u64, position: Point) -> image::RgbaImage {
        let mut image = image::RgbaImage::from_pixel(160, 160, image::Rgba([0, 0, 0, 255]));
        let map = DisplayMap {
            desktop: Rect::new(-200., -50., 200., 200.),
            pixel_width: 400,
            pixel_height: 400,
        };
        let mut animation = Animation::default();
        let start = Instant::now();
        let mut button = ClickConfig::default().buttons[0].clone();
        button.style = style;
        button.color = "#FF0000".into();
        animation.push(Click {
            position,
            button,
            start,
        });
        composite(
            &mut image,
            &animation,
            start + Duration::from_millis(elapsed),
            map,
            Rect::new(100., 60., 160., 160.),
            2.,
        );
        image
    }
    #[test]
    fn every_style_uses_configured_color_and_scaled_region_origin() {
        let center = Point::new(-110., 20.);
        let empty = sample(Style::Ring, 500, center);
        assert!(empty.pixels().all(|pixel| pixel[0] == 0));
        assert_eq!(sample(Style::Ring, 100, Point::new(-151., 20.)), empty);
        let mut variants = vec![];
        for style in [
            Style::Ring,
            Style::Ripple,
            Style::Particles,
            Style::Focus,
            Style::Pulse,
            Style::Fireworks,
            Style::Heart,
            Style::Star,
        ] {
            let frame = sample(style, 150, center);
            assert_ne!(frame, empty);
            assert!(frame.enumerate_pixels().all(|(x, y, p)| p[1] == 0
                && p[2] == 0
                && (p[0] == 0 || (x.abs_diff(80) < 68 && y.abs_diff(80) < 68))));
            assert!(!variants.contains(&frame));
            variants.push(frame);
        }
    }

    #[test]
    fn gif_roundtrip_contains_click_without_cursor_then_clears() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("click.gif");
        let (tx, rx) = mpsc::channel();
        let mut elapsed = 0;
        record_gif(
            GifConfig {
                fps: 5,
                max_seconds: 1,
                countdown: 0,
                show_cursor: false,
                ..Default::default()
            },
            path.clone(),
            RecordingControl::default(),
            move || {
                elapsed += 200;
                Ok(sample(Style::Heart, elapsed, Point::new(-110., 20.)))
            },
            move |result| tx.send(result).unwrap(),
        );
        rx.recv_timeout(Duration::from_secs(8)).unwrap().unwrap();
        let mut options = gif::DecodeOptions::new();
        options.set_color_output(gif::ColorOutput::RGBA);
        let mut decoder = options
            .read_info(std::fs::File::open(path).unwrap())
            .unwrap();
        let mut ink = vec![];
        while let Some(frame) = decoder.read_next_frame().unwrap() {
            ink.push(frame.buffer.as_chunks::<4>().0.iter().any(|p| p[0] > 40));
        }
        assert_eq!(ink.first(), Some(&true));
        assert_eq!(ink.last(), Some(&false));
    }
}
