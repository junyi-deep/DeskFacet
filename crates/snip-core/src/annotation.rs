use crate::geometry::{Point, Rect};
use fontdue::layout::{CoordinateSystem, GlyphPosition, Layout, LayoutSettings, TextStyle};
use image::{RgbaImage, imageops};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tiny_skia::{Paint, PathBuilder, Pixmap, Stroke, Transform};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Tool {
    Select,
    Rectangle,
    RoundedRectangle,
    Diamond,
    Triangle,
    Ellipse,
    Line,
    Polyline,
    Curve,
    Arrow,
    Pen,
    Highlight,
    Text,
    Watermark,
    Number,
    Mosaic,
    Blur,
    Eraser,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArrowStyle {
    Uniform,
    HeadWide,
    TailWide,
    #[default]
    Swallow,
    TriangleFilled,
    TriangleHollow,
    CircleFilled,
    CircleHollow,
    DiamondFilled,
    DiamondHollow,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WatermarkDensity {
    #[default]
    Single,
    Sparse,
    Medium,
    Dense,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WatermarkStyle {
    pub density: WatermarkDensity,
    pub bold: bool,
    pub angle: i16,
    // The decoded image is shared by the live document, undo and render snapshots.
    #[serde(skip)]
    pub image: Option<Arc<RgbaImage>>,
}

impl WatermarkStyle {
    pub fn image_size(&self, width: f32) -> Option<(u32, u32)> {
        let image = self.image.as_ref()?;
        let longest = image.width().max(image.height());
        if longest == 0 {
            return None;
        }
        let scale = (width * 6. + 12.).clamp(13., 512.) / longest as f32;
        Some((
            (image.width() as f32 * scale).round().max(1.) as u32,
            (image.height() as f32 * scale).round().max(1.) as u32,
        ))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Annotation {
    pub tool: Tool,
    pub points: Vec<Point>,
    pub color: [u8; 4],
    pub width: f32,
    pub text: String,
    #[serde(default)]
    pub arrow_style: ArrowStyle,
    #[serde(default)]
    pub watermark: WatermarkStyle,
}
impl Tool {
    pub fn is_text(self) -> bool {
        matches!(self, Self::Text | Self::Watermark)
    }

    pub fn is_typographic(self) -> bool {
        self.is_text() || self == Self::Number
    }

    pub fn text_ink(self, mut color: [u8; 4]) -> [u8; 4] {
        if self == Self::Watermark {
            color[3] = u8::try_from((u16::from(color[3]) * 42 + 50) / 100).unwrap_or(0);
        }
        color
    }

    pub fn is_shape(self) -> bool {
        matches!(
            self,
            Self::Rectangle
                | Self::RoundedRectangle
                | Self::Ellipse
                | Self::Diamond
                | Self::Triangle
        )
    }
    pub fn is_line(self) -> bool {
        matches!(self, Self::Line | Self::Polyline | Self::Curve)
    }
}
impl Annotation {
    pub fn ink(&self) -> [u8; 4] {
        self.tool.text_ink(self.color)
    }
    pub fn path_points(&self) -> Vec<Point> {
        let r = self.bounds();
        match self.tool {
            Tool::Diamond => vec![
                Point::new(r.x + r.width / 2., r.y),
                Point::new(r.right(), r.y + r.height / 2.),
                Point::new(r.x + r.width / 2., r.bottom()),
                Point::new(r.x, r.y + r.height / 2.),
                Point::new(r.x + r.width / 2., r.y),
            ],
            Tool::Triangle => vec![
                Point::new(r.x + r.width / 2., r.y),
                Point::new(r.right(), r.bottom()),
                Point::new(r.x, r.bottom()),
                Point::new(r.x + r.width / 2., r.y),
            ],
            Tool::RoundedRectangle => {
                let radius = r.width.min(r.height) * 0.2;
                let mut points = vec![];
                for (x, y, angle) in [
                    (r.right() - radius, r.y + radius, -90.),
                    (r.right() - radius, r.bottom() - radius, 0.),
                    (r.x + radius, r.bottom() - radius, 90.),
                    (r.x + radius, r.y + radius, 180.),
                ] {
                    for i in 0..=8 {
                        let t = (angle + i as f32 * 90. / 8.).to_radians();
                        points.push(Point::new(x + radius * t.cos(), y + radius * t.sin()));
                    }
                }
                if let Some(p) = points.first().copied() {
                    points.push(p);
                }
                points
            }
            Tool::Curve if self.points.len() > 2 => {
                let mut points = vec![];
                for i in 0..self.points.len() - 1 {
                    let a = self.points[i.saturating_sub(1)];
                    let b = self.points[i];
                    let c = self.points[i + 1];
                    let d = self.points[(i + 2).min(self.points.len() - 1)];
                    for k in 0..8 {
                        let t = k as f32 / 8.;
                        let f = |a: f32, b: f32, c: f32, d: f32| {
                            0.5 * ((2. * b)
                                + (-a + c) * t
                                + (2. * a - 5. * b + 4. * c - d) * t * t
                                + (-a + 3. * b - 3. * c + d) * t * t * t)
                        };
                        points.push(Point::new(f(a.x, b.x, c.x, d.x), f(a.y, b.y, c.y, d.y)));
                    }
                }
                points.push(*self.points.last().unwrap());
                points
            }
            _ => self.points.clone(),
        }
    }
    pub fn number_radius(&self) -> f32 {
        let font = self.width * 6. + 12.;
        (font * 0.7).max(self.text.chars().count() as f32 * font * 0.32 + 4.)
    }
    pub fn arrow_outline(&self) -> Vec<Point> {
        if self.points.len() < 2 {
            return vec![];
        }
        let a = self.points[0];
        let b = *self.points.last().unwrap();
        let dx = b.x - a.x;
        let dy = b.y - a.y;
        let length = dx.hypot(dy);
        if length < 0.01 {
            return vec![];
        }
        let ux = dx / length;
        let uy = dy / length;
        let nx = -uy;
        let ny = ux;
        let head = (self.width * 4. + 10.).min(length * 0.45);
        let (tail, neck, tip) = match self.arrow_style {
            ArrowStyle::Uniform => (0.5, 0.5, 2.),
            ArrowStyle::HeadWide => (0.16, 1.1, 2.4),
            ArrowStyle::TailWide => (2., 0.25, 1.2),
            _ => (0.5, 0.5, 2.),
        };
        let at = |along: f32, side: f32| {
            Point::new(
                a.x + ux * along + nx * side * self.width,
                a.y + uy * along + ny * side * self.width,
            )
        };
        vec![
            at(0., tail),
            at(length - head, neck),
            at(length - head, tip),
            b,
            at(length - head, -tip),
            at(length - head, -neck),
            at(0., -tail),
        ]
    }
    /// Shared shaft/head geometry for preview, export and hit bounds.
    pub fn arrow_parts(&self) -> (Vec<Point>, Vec<Point>, bool) {
        if matches!(
            self.arrow_style,
            ArrowStyle::Uniform | ArrowStyle::HeadWide | ArrowStyle::TailWide
        ) {
            return (self.arrow_outline(), vec![], true);
        }
        if self.points.len() < 2 {
            return (vec![], vec![], true);
        }
        let a = self.points[0];
        let b = *self.points.last().unwrap();
        let length = (b.x - a.x).hypot(b.y - a.y);
        if length < 0.01 {
            return (vec![], vec![], true);
        }
        let ux = (b.x - a.x) / length;
        let uy = (b.y - a.y) / length;
        let r = (self.width * 2. + 5.).min(length * 0.3);
        let at = |x: f32, y: f32| Point::new(a.x + ux * x - uy * y, a.y + uy * x + ux * y);
        let circle = matches!(
            self.arrow_style,
            ArrowStyle::CircleFilled | ArrowStyle::CircleHollow
        );
        let diamond = matches!(
            self.arrow_style,
            ArrowStyle::DiamondFilled | ArrowStyle::DiamondHollow
        );
        let swallow = self.arrow_style == ArrowStyle::Swallow;
        let mut head = if circle {
            (0..32)
                .map(|i| {
                    let t = i as f32 * std::f32::consts::TAU / 32.;
                    at(length - r + r * t.cos(), r * t.sin())
                })
                .collect()
        } else if diamond {
            vec![
                at(length, 0.),
                at(length - r, r),
                at(length - 2. * r, 0.),
                at(length - r, -r),
            ]
        } else if swallow {
            vec![
                at(length, 0.),
                at(length - 2. * r, r),
                at(length - r * 1.3, 0.),
                at(length - 2. * r, -r),
            ]
        } else {
            vec![
                at(length, 0.),
                at(length - 2. * r, r),
                at(length - 2. * r, -r),
            ]
        };
        head.push(head[0]);
        let end = length - if swallow { r * 1.3 } else { r * 2. };
        let half = self.width * 0.5;
        let shaft = vec![
            at(0., half),
            at(end, half),
            at(end, -half),
            at(0., -half),
            at(0., half),
        ];
        let filled = !matches!(
            self.arrow_style,
            ArrowStyle::TriangleHollow | ArrowStyle::CircleHollow | ArrowStyle::DiamondHollow
        );
        (shaft, head, filled)
    }
    pub fn bounds(&self) -> Rect {
        if self.points.is_empty() {
            return Rect::new(0., 0., 0., 0.);
        }
        if self.tool == Tool::Number {
            let p = self.points[0];
            let r = self.number_radius();
            return Rect::new(p.x - r, p.y - r, r * 2., r * 2.);
        }

        let mut r = Rect::new(f32::MAX, f32::MAX, 0., 0.);
        let mut right = f32::MIN;
        let mut bottom = f32::MIN;
        let arrow = if self.tool == Tool::Arrow {
            let (mut shaft, head, _) = self.arrow_parts();
            shaft.extend(head);
            shaft
        } else {
            vec![]
        };
        let points = if arrow.is_empty() {
            &self.points
        } else {
            &arrow
        };
        for p in points {
            r.x = r.x.min(p.x);
            r.y = r.y.min(p.y);
            right = right.max(p.x);
            bottom = bottom.max(p.y);
        }
        r.width = (right - r.x).max(1.);
        r.height = (bottom - r.y).max(1.);
        if self.tool == Tool::Watermark {
            if let Some((width, height)) = self.watermark.image_size(self.width) {
                r.width = width as f32;
                r.height = height as f32;
            }
            if self.watermark.angle != 0 {
                let (width, height) = rotated_size(r.width, r.height, self.watermark.angle);
                r.x += (r.width - width) / 2.;
                r.y += (r.height - height) / 2.;
                r.width = width;
                r.height = height;
            }
        }
        r
    }
    /// Drawing tools can grab a shape's outline while its interior remains
    /// free for nested marks. Padding is measured in source pixels.
    pub fn hit_ink(&self, p: Point, padding: f32) -> bool {
        if self.points.is_empty() {
            return false;
        }
        let r = self.bounds();
        let margin = padding + self.width * 0.5;
        if p.x < r.x - margin
            || p.y < r.y - margin
            || p.x > r.right() + margin
            || p.y > r.bottom() + margin
        {
            return false;
        }
        let dx = (p.x - r.x - r.width / 2.).abs();
        let dy = (p.y - r.y - r.height / 2.).abs();
        let near = |points: &[Point]| {
            points.windows(2).any(|pair| {
                let (a, b) = (pair[0], pair[1]);
                let (x, y) = (b.x - a.x, b.y - a.y);
                let t = (((p.x - a.x) * x + (p.y - a.y) * y) / (x * x + y * y).max(f32::EPSILON))
                    .clamp(0., 1.);
                (p.x - a.x - t * x).hypot(p.y - a.y - t * y) <= margin
            })
        };
        match self.tool {
            Tool::Text | Tool::Watermark => true,
            Tool::Number => dx.hypot(dy) <= self.number_radius() + padding,
            Tool::Rectangle => dx >= r.width / 2. - margin || dy >= r.height / 2. - margin,
            Tool::Ellipse => {
                let inside = |offset: f32| {
                    let rx = r.width / 2. + offset;
                    let ry = r.height / 2. + offset;
                    rx > 0. && ry > 0. && (dx / rx).hypot(dy / ry) <= 1.
                };
                inside(margin) && !inside(-margin)
            }
            Tool::Diamond | Tool::Triangle | Tool::RoundedRectangle => near(&self.path_points()),
            Tool::Arrow => {
                let (shaft, head, _) = self.arrow_parts();
                near(&self.points) || near(&shaft) || near(&head)
            }
            Tool::Curve => near(&self.path_points()),
            _ => near(&self.points),
        }
    }
    pub fn translate(&mut self, dx: f32, dy: f32) {
        for p in &mut self.points {
            p.x += dx;
            p.y += dy;
        }
    }
}
#[derive(Clone)]
pub struct Document {
    pub original: Arc<RgbaImage>,
    pub font: Option<Arc<fontdue::Font>>,
    pub objects: Vec<Annotation>,
    undo: Vec<Vec<Annotation>>,
    redo: Vec<Vec<Annotation>>,
}
impl Document {
    pub fn new(image: Arc<RgbaImage>) -> Self {
        Self {
            original: image,
            font: None,
            objects: vec![],
            undo: vec![],
            redo: vec![],
        }
    }
    /// Rendering does not need expensive undo/redo history snapshots.
    pub fn render_snapshot(&self) -> Self {
        Self {
            original: self.original.clone(),
            font: self.font.clone(),
            objects: self.objects.clone(),
            undo: vec![],
            redo: vec![],
        }
    }
    pub fn checkpoint(&mut self) {
        if self.undo.len() >= 100 {
            self.undo.remove(0);
        }
        self.undo.push(self.objects.clone());
        self.redo.clear();
    }
    pub fn add(&mut self, a: Annotation) {
        self.checkpoint();
        self.objects.push(a);
    }
    /// Rebase source pixels and every history snapshot after resizing a screen
    /// selection. Marks retain their physical desktop position; export clips.
    pub fn reframe(&mut self, image: Arc<RgbaImage>, dx: f32, dy: f32) {
        self.original = image;
        for object in &mut self.objects {
            object.translate(dx, dy);
        }
        for snapshot in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            for object in snapshot {
                object.translate(dx, dy);
            }
        }
    }
    pub fn undo(&mut self) {
        if let Some(v) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.objects, v));
        }
    }
    pub fn redo(&mut self) {
        if let Some(v) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.objects, v));
        }
    }
    pub fn remove_at(&mut self, p: Point) {
        if let Some(i) = self.hit(p) {
            self.checkpoint();
            self.objects.remove(i);
        }
    }
    pub fn remove_at_radius(&mut self, p: Point, radius: f32) {
        if let Some(i) = self.objects.iter().rposition(|a| {
            let r = a.bounds();
            let x = p.x.clamp(r.x, r.right());
            let y = p.y.clamp(r.y, r.bottom());
            (p.x - x).hypot(p.y - y) <= radius
        }) {
            self.checkpoint();
            self.objects.remove(i);
        }
    }
    pub fn hit(&self, p: Point) -> Option<usize> {
        self.objects.iter().rposition(|a| {
            let r = a.bounds();
            Rect::new(r.x - 8., r.y - 8., r.width + 16., r.height + 16.).contains(p)
        })
    }
    /// Composites once for export. Source pixels are never edited in place.
    pub fn flatten(&self) -> RgbaImage {
        let mut output = (*self.original).clone();
        for a in &self.objects {
            if a.points.is_empty() {
                continue;
            }
            if a.tool == Tool::Watermark
                && let Some(source) = &a.watermark.image
                && let Some((width, height)) = a.watermark.image_size(a.width)
            {
                let tile = imageops::resize(
                    source.as_ref(),
                    width,
                    height,
                    imageops::FilterType::Triangle,
                );
                draw_watermark_tile(&mut output, tile, a, width.min(height) as f32 / 2.);
                continue;
            }
            if a.tool.is_text() {
                if let Some(font) = &self.font {
                    draw_text(&mut output, font, a);
                }
                continue;
            }
            if matches!(a.tool, Tool::Blur | Tool::Mosaic) {
                let (x, y, w, h) = a.bounds().pixel_bounds(output.width(), output.height());
                if w == 0 || h == 0 {
                    continue;
                }
                let region = imageops::crop_imm(&output, x, y, w, h).to_image();
                let filtered = if a.tool == Tool::Blur {
                    imageops::blur(&region, a.width.max(3.))
                } else {
                    let small = imageops::resize(
                        &region,
                        (w / (a.width * 3.).clamp(2., 96.) as u32).max(1),
                        (h / (a.width * 3.).clamp(2., 96.) as u32).max(1),
                        imageops::FilterType::Triangle,
                    );
                    imageops::resize(&small, w, h, imageops::FilterType::Nearest)
                };
                imageops::replace(&mut output, &filtered, x as i64, y as i64);
                continue;
            }
            let Some(mut layer) = Pixmap::new(output.width(), output.height()) else {
                continue;
            };
            let mut paint = Paint::default();
            let [r, g, b, alpha] = a.color;
            paint.set_color_rgba8(r, g, b, if a.tool == Tool::Highlight { 70 } else { alpha });
            paint.anti_alias = true;
            let stroke = Stroke {
                width: if a.tool == Tool::Highlight {
                    a.width * 5.
                } else {
                    a.width
                },
                line_cap: tiny_skia::LineCap::Round,
                line_join: tiny_skia::LineJoin::Round,
                ..Default::default()
            };
            let mut pb = PathBuilder::new();
            let rect = a.bounds();
            match a.tool {
                Tool::Number => {
                    let p = a.points[0];
                    pb.push_circle(p.x, p.y, a.number_radius());
                }
                Tool::Arrow => {
                    let (shaft, head, filled) = a.arrow_parts();
                    for (points, fill) in [(shaft, true), (head, filled)] {
                        let mut path = PathBuilder::new();
                        if let Some(first) = points.first() {
                            path.move_to(first.x, first.y);
                            for p in points.iter().skip(1) {
                                path.line_to(p.x, p.y);
                            }
                            path.close();
                            if let Some(path) = path.finish() {
                                if fill {
                                    layer.fill_path(
                                        &path,
                                        &paint,
                                        tiny_skia::FillRule::Winding,
                                        Transform::identity(),
                                        None,
                                    );
                                } else {
                                    layer.stroke_path(
                                        &path,
                                        &paint,
                                        &stroke,
                                        Transform::identity(),
                                        None,
                                    );
                                }
                            }
                        }
                    }
                }
                Tool::Rectangle => {
                    if let Some(r) =
                        tiny_skia::Rect::from_xywh(rect.x, rect.y, rect.width, rect.height)
                    {
                        pb.push_rect(r);
                    }
                }
                Tool::Ellipse => {
                    if let Some(r) =
                        tiny_skia::Rect::from_xywh(rect.x, rect.y, rect.width, rect.height)
                    {
                        pb.push_oval(r);
                    }
                }
                _ => {
                    let points = a.path_points();
                    pb.move_to(points[0].x, points[0].y);
                    for p in points.iter().skip(1) {
                        pb.line_to(p.x, p.y);
                    }
                }
            }
            if let Some(path) = pb.finish() {
                if matches!(a.tool, Tool::Arrow | Tool::Number) {
                    layer.fill_path(
                        &path,
                        &paint,
                        tiny_skia::FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                } else {
                    layer.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
                }
            }
            // tiny-skia stores premultiplied RGBA; image expects straight RGBA.
            for (dst, src) in output.pixels_mut().zip(layer.pixels()) {
                let alpha = src.alpha() as f32 / 255.;
                if alpha == 0. {
                    continue;
                }
                for (i, value) in [src.red(), src.green(), src.blue()].iter().enumerate() {
                    dst[i] = (*value as f32 + dst[i] as f32 * (1. - alpha))
                        .round()
                        .min(255.) as u8;
                }
                dst[3] = (src.alpha() as f32 + dst[3] as f32 * (1. - alpha))
                    .round()
                    .min(255.) as u8;
            }
            if a.tool == Tool::Number
                && let Some(font) = &self.font
            {
                draw_text(&mut output, font, a);
            }
        }
        output
    }
}
#[cfg(test)]
mod reframe_tests {
    use super::*;
    #[test]
    fn new_shapes_and_curves_export_visible_paths_without_mutating_source() {
        for tool in [
            Tool::RoundedRectangle,
            Tool::Diamond,
            Tool::Triangle,
            Tool::Polyline,
            Tool::Curve,
        ] {
            let mut doc = Document::new(Arc::new(RgbaImage::new(100, 100)));
            let points = vec![
                Point::new(10., 20.),
                Point::new(70., 30.),
                Point::new(50., 80.),
            ];
            let a = Annotation {
                tool,
                points: points.clone(),
                color: [220, 20, 30, 255],
                width: 3.,
                text: String::new(),
                arrow_style: ArrowStyle::default(),
                watermark: Default::default(),
            };
            let path = a.path_points();
            assert!(path.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
            if tool.is_shape() {
                assert_eq!(path.first(), path.last());
            }
            if tool == Tool::Curve {
                assert!(path.len() > points.len());
                assert_eq!(path.first(), points.first());
                assert_eq!(path.last(), points.last());
            }
            doc.add(a);
            assert!(doc.flatten().pixels().any(|p| p[3] != 0), "{tool:?}");
            assert!(doc.original.pixels().all(|p| p[3] == 0));
            doc.undo();
            assert!(doc.objects.is_empty());
        }
    }

    #[test]
    fn all_arrow_heads_export_and_hollow_heads_preserve_background() {
        for style in [
            ArrowStyle::Swallow,
            ArrowStyle::TriangleFilled,
            ArrowStyle::TriangleHollow,
            ArrowStyle::CircleFilled,
            ArrowStyle::CircleHollow,
            ArrowStyle::DiamondFilled,
            ArrowStyle::DiamondHollow,
        ] {
            let original = Arc::new(RgbaImage::from_pixel(160, 80, image::Rgba([255; 4])));
            let mut doc = Document::new(original.clone());
            let a = Annotation {
                tool: Tool::Arrow,
                points: vec![Point::new(10., 40.), Point::new(140., 40.)],
                color: [240, 0, 0, 255],
                width: 3.,
                text: String::new(),
                arrow_style: style,
                watermark: Default::default(),
            };
            let (shaft, head, filled) = a.arrow_parts();
            assert!(!shaft.is_empty() && !head.is_empty());
            doc.add(a);
            let output = doc.flatten();
            assert!(output.pixels().any(|p| p[1] < 200));
            if !filled {
                assert_eq!(output.get_pixel(129, 40).0, [255; 4], "{style:?}");
            }
            assert!(original.pixels().all(|p| p.0 == [255; 4]));
        }
    }

    #[test]
    fn render_snapshot_excludes_history_but_keeps_pixels_and_annotations() {
        let mut doc = Document::new(Arc::new(RgbaImage::new(100, 100)));
        doc.add(Annotation {
            tool: Tool::Rectangle,
            points: vec![Point::new(10., 10.), Point::new(90., 90.)],
            color: [255, 0, 0, 255],
            width: 3.,
            text: String::new(),
            arrow_style: ArrowStyle::default(),
            watermark: Default::default(),
        });
        let mut snapshot = doc.render_snapshot();
        assert_eq!(snapshot.flatten(), doc.flatten());
        snapshot.undo();
        assert_eq!(snapshot.objects.len(), 1);
        doc.undo();
        assert!(doc.objects.is_empty());
    }

    #[test]
    fn crop_rebase_preserves_desktop_marks_and_undo_coordinates() {
        let mut doc = Document::new(Arc::new(RgbaImage::new(100, 100)));
        doc.add(Annotation {
            tool: Tool::Rectangle,
            points: vec![Point::new(20., 30.), Point::new(40., 50.)],
            color: [20, 20, 200, 255],
            width: 2.,
            text: String::new(),
            arrow_style: ArrowStyle::default(),
            watermark: Default::default(),
        });
        doc.checkpoint();
        doc.objects[0].translate(10., 0.);
        doc.reframe(Arc::new(RgbaImage::new(150, 120)), -15., -5.);
        assert_eq!(doc.objects[0].points[0], Point::new(15., 25.));
        assert_eq!(doc.flatten().dimensions(), (150, 120));
        doc.undo();
        assert_eq!(doc.objects[0].points[0], Point::new(5., 25.));
        doc.redo();
        assert_eq!(doc.objects[0].points[0], Point::new(15., 25.));
        assert!(doc.original.pixels().all(|p| p.0 == [0, 0, 0, 0]));
    }
}
fn rotated_size(width: f32, height: f32, angle: i16) -> (f32, f32) {
    let (sin, cos) = f32::from(angle).to_radians().sin_cos();
    (
        width * cos.abs() + height * sin.abs(),
        width * sin.abs() + height * cos.abs(),
    )
}

fn rotate_watermark(tile: &RgbaImage, angle: i16) -> Option<RgbaImage> {
    use tiny_skia::{FilterQuality, PixmapPaint};
    let mut source = Pixmap::new(tile.width(), tile.height())?;
    for (pixel, rgba) in source
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(tile.pixels())
    {
        let [red, green, blue, alpha] = rgba.0;
        let premultiply = |value: u8| ((u16::from(value) * u16::from(alpha) + 127) / 255) as u8;
        pixel.copy_from_slice(&[
            premultiply(red),
            premultiply(green),
            premultiply(blue),
            alpha,
        ]);
    }
    let (width, height) = (tile.width() as f32, tile.height() as f32);
    let (rotated_width, rotated_height) = rotated_size(width, height, angle);
    let mut rotated = Pixmap::new(rotated_width.ceil() as u32, rotated_height.ceil() as u32)?;
    let transform = Transform::from_translate(-width / 2., -height / 2.)
        .post_rotate(f32::from(angle))
        .post_translate(rotated.width() as f32 / 2., rotated.height() as f32 / 2.);
    rotated.draw_pixmap(
        0,
        0,
        source.as_ref(),
        &PixmapPaint {
            quality: FilterQuality::Bilinear,
            ..Default::default()
        },
        transform,
        None,
    );
    let mut tile = RgbaImage::new(rotated.width(), rotated.height());
    for (pixel, rgba) in tile.pixels_mut().zip(rotated.pixels()) {
        let color = rgba.demultiply();
        pixel.0 = [color.red(), color.green(), color.blue(), color.alpha()];
    }
    Some(tile)
}

fn watermark_spacing(density: WatermarkDensity) -> f32 {
    match density {
        WatermarkDensity::Single => 0.,
        WatermarkDensity::Sparse => 8.,
        WatermarkDensity::Medium => 4.,
        WatermarkDensity::Dense => 2.,
    }
}

fn draw_watermark_tile(image: &mut RgbaImage, tile: RgbaImage, a: &Annotation, reference: f32) {
    let size = tile.dimensions();
    let tile = if a.watermark.angle != 0 {
        rotate_watermark(&tile, a.watermark.angle).unwrap_or(tile)
    } else {
        tile
    };
    let spacing = watermark_spacing(a.watermark.density);
    if spacing == 0. {
        let x = a.points[0].x + (size.0 as f32 - tile.width() as f32) / 2.;
        let y = a.points[0].y + (size.1 as f32 - tile.height() as f32) / 2.;
        imageops::overlay(image, &tile, x.round() as i64, y.round() as i64);
        return;
    }
    let step_x = (tile.width() + (reference * spacing).ceil() as u32).max(24);
    let step_y = (tile.height() + (reference * spacing * 0.6).ceil() as u32).max(24);
    for (row, y) in (0..image.height()).step_by(step_y as usize).enumerate() {
        let shift = if row % 2 == 0 {
            0
        } else {
            i64::from(step_x / 2)
        };
        for x in (0..image.width()).step_by(step_x as usize) {
            imageops::overlay(image, &tile, i64::from(x) - shift, i64::from(y));
        }
    }
}

/// Line spacing shared by the inline editor and the exported image.
pub const TEXT_LINE_HEIGHT: f32 = 1.3;
/// Larger edits stay in the native text field without queuing a raster job.
pub const MAX_TEXT_PREVIEW_BYTES: usize = 16 * 1024;

/// Rasterize only the visible glyphs of an in-progress text annotation.
/// Returns the tile's top-left in source pixels and its straight-alpha RGBA
/// pixels. The editor can fall back to its text field for unusually large input.
pub fn text_preview(
    font: &fontdue::Font,
    a: &Annotation,
    image_width: u32,
    image_height: u32,
) -> Option<(Point, RgbaImage)> {
    const MAX_PIXELS: usize = 4 * 1024 * 1024; // 16 MiB RGBA
    let p = a.points.first()?;
    if a.tool != Tool::Text
        || a.text.is_empty()
        || a.text.len() > MAX_TEXT_PREVIEW_BYTES
        || a.color[3] == 0
        || !p.x.is_finite()
        || !p.y.is_finite()
        || !(0.0..=512.0).contains(&(a.width * 6. + 12.))
    {
        return None;
    }
    let (w, h) = (
        i32::try_from(image_width).ok()?,
        i32::try_from(image_height).ok()?,
    );
    let (mut left, mut top, mut right, mut bottom) = (w, h, 0, 0);
    let mut visible = Vec::new();
    // Bound rasterization work separately: combining marks can overlap.
    let mut work = 0usize;
    layout_text(font, a, image_height, |line| {
        for glyph in line {
            let (x, y) = (glyph.x as i32, glyph.y as i32);
            let end_x = x.saturating_add(glyph.width as i32).min(w);
            let end_y = y.saturating_add(glyph.height as i32).min(h);
            if end_x <= x.max(0) || end_y <= y.max(0) {
                continue;
            }
            left = left.min(x.max(0));
            top = top.min(y.max(0));
            right = right.max(end_x);
            bottom = bottom.max(end_y);
            work += glyph.width * glyph.height;
            visible.push(*glyph);
        }
    });
    if visible.is_empty() || work > 2 * MAX_PIXELS {
        return None;
    }
    let (width, height) = ((right - left) as u32, (bottom - top) as u32);
    if width.max(height) > 8192 || width as usize * height as usize > MAX_PIXELS {
        return None;
    }
    let mut tile = RgbaImage::new(width, height);
    draw_glyphs(&mut tile, font, a, &visible, (left, top));
    Some((Point::new(left as f32, top as f32), tile))
}

fn draw_text(image: &mut RgbaImage, font: &fontdue::Font, a: &Annotation) {
    if a.tool == Tool::Watermark
        && (a.watermark.density != WatermarkDensity::Single || a.watermark.angle != 0)
    {
        let font_px = a.width * 6. + 12.;
        let tile_width = (a.text.chars().count() as f32 * font_px * 1.3 + 4.).ceil() as u32;
        let tile_height = (font_px * 1.6 + 4.).ceil() as u32;
        let mut tile = RgbaImage::new(
            tile_width.clamp(1, image.width().max(1)),
            tile_height.clamp(1, image.height().max(1)),
        );
        let mut stamp = a.clone();
        stamp.points[0] = Point::new(0., 0.);
        stamp.watermark.density = WatermarkDensity::Single;
        stamp.watermark.angle = 0;
        draw_text(&mut tile, font, &stamp);
        let ink_width = tile
            .enumerate_pixels()
            .filter(|(_, _, p)| p[3] > 0)
            .map(|(x, _, _)| x + 1)
            .max()
            .unwrap_or(0);
        if ink_width == 0 {
            return;
        }
        let tile = imageops::crop_imm(&tile, 0, 0, ink_width, tile.height()).to_image();
        draw_watermark_tile(image, tile, a, font_px);
        return;
    }
    layout_text(font, a, image.height(), |line| {
        draw_glyphs(image, font, a, line, (0, 0));
    });
}

fn layout_text(
    font: &fontdue::Font,
    a: &Annotation,
    image_height: u32,
    mut visit: impl FnMut(&[GlyphPosition]),
) {
    let mut layout = Layout::new(CoordinateSystem::PositiveYDown);
    let mut layout_line = |text: &str, y| {
        layout.reset(&LayoutSettings {
            x: if a.tool == Tool::Number {
                0.
            } else {
                a.points[0].x
            },
            y: if a.tool == Tool::Number { 0. } else { y },
            ..Default::default()
        });
        layout.append(&[font], &TextStyle::new(text, a.width * 6. + 12., 0));
        visit(layout.glyphs());
    };
    if a.tool == Tool::Text {
        let height = (a.width * 6. + 12.) * TEXT_LINE_HEIGHT;
        for (row, line) in a.text.split('\n').enumerate() {
            let y = a.points[0].y + row as f32 * height;
            if y >= image_height as f32 {
                break;
            }
            if !line.is_empty() {
                layout_line(line, y);
            }
        }
    } else {
        layout_line(&a.text, a.points[0].y);
    }
}

fn draw_glyphs(
    image: &mut RgbaImage,
    font: &fontdue::Font,
    a: &Annotation,
    glyphs: &[GlyphPosition],
    origin: (i32, i32),
) {
    let mut offset = Point::new(0., 0.);
    if a.tool == Tool::Number && !glyphs.is_empty() {
        let minx = glyphs.iter().map(|g| g.x).fold(f32::MAX, f32::min);
        let miny = glyphs.iter().map(|g| g.y).fold(f32::MAX, f32::min);
        let maxx = glyphs
            .iter()
            .map(|g| g.x + g.width as f32)
            .fold(f32::MIN, f32::max);
        let maxy = glyphs
            .iter()
            .map(|g| g.y + g.height as f32)
            .fold(f32::MIN, f32::max);
        offset = Point::new(
            a.points[0].x - (minx + maxx) / 2.,
            a.points[0].y - (miny + maxy) / 2.,
        );
    }
    let ink = if a.tool == Tool::Number {
        if (a.color[0] as f32 * 0.2126 + a.color[1] as f32 * 0.7152 + a.color[2] as f32 * 0.0722)
            > 165.
        {
            [20, 20, 20, 255]
        } else {
            [255, 255, 255, 255]
        }
    } else {
        a.ink()
    };
    for glyph in glyphs {
        // Round in document space before subtracting the tile origin.
        let left = (glyph.x + offset.x) as i32 - origin.0;
        let top = (glyph.y + offset.y) as i32 - origin.1;
        let (metrics, bitmap) = font.rasterize_config(glyph.key);
        let bold = if a.tool == Tool::Watermark && a.watermark.bold {
            ((a.width * 6. + 12.) / 22.).round().clamp(1., 8.) as usize
        } else {
            0
        };
        for y in 0..metrics.height {
            for x in 0..metrics.width + bold {
                let px = left + x as i32;
                let py = top + y as i32;
                if px < 0 || py < 0 || px >= image.width() as i32 || py >= image.height() as i32 {
                    continue;
                }
                let coverage = (x.saturating_sub(bold)..=x.min(metrics.width.saturating_sub(1)))
                    .map(|sample| bitmap[y * metrics.width + sample])
                    .max()
                    .unwrap_or(0);
                let alpha = coverage as f32 / 255. * ink[3] as f32 / 255.;
                if alpha == 0. {
                    continue;
                }
                let pixel = image.get_pixel_mut(px as u32, py as u32);
                let retained = pixel[3] as f32 / 255. * (1. - alpha);
                let coverage = alpha + retained;
                for c in 0..3 {
                    pixel[c] = ((pixel[c] as f32 * retained + ink[c] as f32 * alpha) / coverage)
                        .round() as u8;
                }
                pixel[3] = (coverage * 255.).round() as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_test_font() -> Arc<fontdue::Font> {
        static FONT: std::sync::OnceLock<Arc<fontdue::Font>> = std::sync::OnceLock::new();
        FONT.get_or_init(|| {
            let bytes = [
                "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
                "C:/Windows/Fonts/msyh.ttc",
                "/System/Library/Fonts/Supplemental/Arial.ttf",
                "C:/Windows/Fonts/arial.ttf",
            ]
            .iter()
            .find_map(|path| std::fs::read(path).ok())
            .expect("system annotation font");
            Arc::new(fontdue::Font::from_bytes(bytes, Default::default()).unwrap())
        })
        .clone()
    }

    #[test]
    fn undo_redo_and_source_immutable() {
        let source = Arc::new(RgbaImage::from_pixel(40, 40, image::Rgba([255; 4])));
        let mut d = Document::new(source.clone());
        d.add(Annotation {
            tool: Tool::Rectangle,
            points: vec![Point::new(5., 5.), Point::new(30., 30.)],
            color: [255, 0, 0, 255],
            width: 3.,
            text: String::new(),
            arrow_style: ArrowStyle::default(),
            watermark: Default::default(),
        });
        assert_ne!(d.flatten(), *source);
        assert_eq!(source.get_pixel(5, 5).0, [255; 4]);
        d.undo();
        assert_eq!(d.flatten(), *source);
        d.redo();
        assert_eq!(d.objects.len(), 1);
    }
    #[test]
    fn text_export_preserves_empty_lines_and_alignment() {
        let mut doc = Document::new(Arc::new(RgbaImage::new(100, 117)));
        doc.font = Some(text_test_font());
        doc.add(Annotation {
            tool: Tool::Text,
            points: vec![Point::new(5., 0.), Point::new(95., 117.)],
            color: [255, 0, 0, 255],
            width: 3., // 30 px font, 39 px line height
            text: "Hi\n\nHi".into(),
            arrow_style: Default::default(),
            watermark: Default::default(),
        });
        let output = doc.flatten();
        let row = |y| imageops::crop_imm(&output, 0, y, 100, 39).to_image();
        assert!(row(0).pixels().any(|p| p[3] != 0));
        assert!(row(39).pixels().all(|p| p[3] == 0));
        assert_eq!(row(0), row(78));
    }

    #[test]
    fn text_preview_matches_export_during_composition_and_clipping() {
        let font = text_test_font();
        let mut doc = Document::new(Arc::new(RgbaImage::new(180, 114)));
        doc.font = Some(font.clone());
        for (x, y, text) in [
            (18.75, 6.25, "chuang"),
            (18.75, 6.25, "窗"),
            (18.75, 6.25, "窗口"),
            (-9.75, -8.25, "窗口\n\nText"),
            (155.25, 92.5, "窗口"),
        ] {
            let a = Annotation {
                tool: Tool::Text,
                points: vec![Point::new(x, y)],
                color: [235, 53, 91, 177],
                width: 3.25,
                text: text.into(),
                arrow_style: Default::default(),
                watermark: Default::default(),
            };
            let (origin, tile) = text_preview(&font, &a, 180, 114).unwrap();
            assert!(tile.width() < 180 && tile.height() < 114);
            assert!(tile.pixels().any(|p| p[0] == 235 && p[3] != 0));
            let mut preview = RgbaImage::new(180, 114);
            imageops::replace(&mut preview, &tile, origin.x as i64, origin.y as i64);
            doc.objects = vec![a];
            assert_eq!(preview, doc.flatten(), "{text} at ({x}, {y})");
        }
    }

    #[test]
    fn text_preview_skips_invisible_or_oversized_layers() {
        let font = text_test_font();
        let mut a = Annotation {
            tool: Tool::Text,
            points: vec![Point::new(5., 5.)],
            color: [255; 4],
            width: 3.,
            text: "   \n".into(),
            arrow_style: Default::default(),
            watermark: Default::default(),
        };
        assert!(text_preview(&font, &a, 80, 80).is_none());
        a.text = "Hi".into();
        assert!(text_preview(&font, &a, 4, 4).is_none());
        a.text = "W".repeat(16 * 1024 + 1);
        assert!(text_preview(&font, &a, 80, 80).is_none());
        a.text = "W".repeat(512);
        assert!(text_preview(&font, &a, 20000, 80).is_none());
        a.text = format!("{}{}W", "W".repeat(100), "\n".repeat(60));
        assert!(text_preview(&font, &a, 4000, 4000).is_none());
    }

    #[test]
    fn pixel_filters_clip_to_image() {
        let mut d = Document::new(Arc::new(RgbaImage::new(20, 20)));
        d.add(Annotation {
            tool: Tool::Mosaic,
            points: vec![Point::new(-10., -10.), Point::new(30., 30.)],
            color: [0; 4],
            width: 4.,
            text: String::new(),
            arrow_style: ArrowStyle::default(),
            watermark: Default::default(),
        });
        assert_eq!(d.flatten().dimensions(), (20, 20));
    }
}

#[cfg(test)]
mod new_tool_tests {
    use super::*;
    fn arrow(style: ArrowStyle) -> Annotation {
        Annotation {
            tool: Tool::Arrow,
            points: vec![Point::new(30., 80.), Point::new(200., 80.)],
            color: [255, 0, 0, 255],
            width: 8.,
            text: String::new(),
            arrow_style: style,
            watermark: Default::default(),
        }
    }
    #[test]
    fn direct_hit_does_not_capture_empty_space_around_strokes() {
        let mut a = arrow(ArrowStyle::Uniform);
        a.points = vec![Point::new(10., 10.), Point::new(110., 110.)];
        let center = Point::new(60., 60.);
        for tool in [
            Tool::Line,
            Tool::Pen,
            Tool::Highlight,
            Tool::Polyline,
            Tool::Curve,
            Tool::Arrow,
        ] {
            a.tool = tool;
            assert!(a.hit_ink(center, 3.));
            assert!(!a.hit_ink(Point::new(20., 100.), 3.));
        }
        for tool in [
            Tool::Rectangle,
            Tool::Ellipse,
            Tool::Diamond,
            Tool::Triangle,
            Tool::RoundedRectangle,
        ] {
            a.tool = tool;
            assert!(!a.hit_ink(center, 3.));
            assert!(a.hit_ink(Point::new(60., 10.), 3.));
        }
    }

    #[test]
    fn arrow_styles_have_distinct_taper_and_zero_length_is_safe() {
        let uniform = arrow(ArrowStyle::Uniform).arrow_outline();
        let head = arrow(ArrowStyle::HeadWide).arrow_outline();
        let tail = arrow(ArrowStyle::TailWide).arrow_outline();
        assert_eq!(uniform[0].y - uniform[6].y, uniform[1].y - uniform[5].y);
        assert!(head[0].y - head[6].y < head[1].y - head[5].y);
        assert!(tail[0].y - tail[6].y > tail[1].y - tail[5].y);
        let mut zero = arrow(ArrowStyle::HeadWide);
        zero.points[1] = zero.points[0];
        assert!(zero.arrow_outline().is_empty());
    }
    #[test]
    fn arrow_style_is_exported_and_undoable() {
        let mut doc = Document::new(Arc::new(RgbaImage::from_pixel(
            240,
            160,
            image::Rgba([255; 4]),
        )));
        doc.add(arrow(ArrowStyle::Uniform));
        let first = doc.flatten();
        doc.checkpoint();
        doc.objects[0].arrow_style = ArrowStyle::TailWide;
        assert_ne!(first, doc.flatten());
        doc.undo();
        assert_eq!(first, doc.flatten());
    }
    #[test]
    fn number_circle_is_hit_testable_and_exported_without_changing_source() {
        let source = Arc::new(RgbaImage::from_pixel(120, 120, image::Rgba([255; 4])));
        let mut doc = Document::new(source.clone());
        doc.add(Annotation {
            tool: Tool::Number,
            points: vec![Point::new(60., 60.)],
            width: 3.,
            color: [200, 0, 0, 255],
            text: "12".into(),
            arrow_style: ArrowStyle::default(),
            watermark: Default::default(),
        });
        assert_eq!(doc.hit(Point::new(50., 60.)), Some(0));
        assert_ne!(doc.flatten(), *source);
        doc.undo();
        assert_eq!(doc.flatten(), *source);
    }
}
