//! The inline field owns the input session. Its ink is a small transparent
//! crop from the same rasterizer as the saved image, independent of the
//! textarea's scroll position and content mask.
use super::*;
use gpui_kit::base::input::RopeExt;

#[derive(Clone, PartialEq)]
struct Request {
    text: SharedString,
    width: f32,
    color: [u8; 4],
    limit: (u32, u32),
}

#[derive(Clone)]
struct Ink {
    offset: ImagePoint,
    size: ImagePoint,
    texture: Arc<RenderImage>,
}

#[derive(Default)]
pub(super) struct Preview {
    // At most one running job and one desired result, even during fast typing.
    wanted: Option<Request>,
    busy: bool,
    ink: Option<Ink>,
}

#[cfg(test)]
impl Preview {
    pub(super) fn texture(&self) -> Option<&Arc<RenderImage>> {
        self.ink.as_ref().map(|ink| &ink.texture)
    }
}

impl Request {
    fn rasterize(&self, font: Option<Arc<snip_core::fontdue::Font>>) -> Option<Ink> {
        let font = font.or_else(|| annotation_font().ok())?;
        // Keep native shaping for complex scripts, tabs and missing glyphs.
        let supported = self.text.chars().all(|c| match c {
            '\n' => true,
            // Pinyin, Han characters, punctuation and full-width forms.
            ' '..='~'
            | '\u{3400}'..='\u{9fff}'
            | '\u{3000}'..='\u{303f}'
            | '\u{ff01}'..='\u{ff5e}'
            | '‘'..='‟'
            | '…'
            | '—' => font.has_glyph(c),
            _ => false,
        });
        if !supported {
            return None;
        }
        // An integral margin preserves negative bearings without tying the
        // cache to a particular drag position or display scale.
        let margin = (self.width * 6. + 12.).ceil();
        let mark = Annotation {
            tool: Tool::Text,
            points: vec![ImagePoint::new(margin, margin)],
            text: self.text.to_string(),
            width: self.width,
            color: self.color,
            arrow_style: Default::default(),
            watermark: Default::default(),
        };
        let (origin, pixels) = snip_core::annotation::text_preview(
            &font,
            &mark,
            self.limit.0.saturating_add(margin as u32),
            self.limit.1.saturating_add(margin as u32),
        )?;
        Some(Ink {
            offset: ImagePoint::new(origin.x - margin, origin.y - margin),
            size: ImagePoint::new(pixels.width() as f32, pixels.height() as f32),
            texture: app::texture(&pixels),
        })
    }
}

impl EditorView {
    pub(super) fn clear_text_preview(&mut self, cx: &mut App) {
        self.text_preview.wanted = None;
        if let Some(ink) = self.text_preview.ink.take() {
            app::retire_texture(self.texture_window, ink.texture, cx);
        }
    }

    fn render_text_preview(&mut self, cx: &mut Context<Self>) {
        if self.text_preview.busy {
            return;
        }
        let Some(request) = self.text_preview.wanted.clone() else {
            return;
        };
        self.text_preview.busy = true;
        let font = self.doc.font.clone();
        let work = cx.background_executor().spawn(async move {
            let ink = request.rasterize(font);
            (request, ink)
        });
        cx.spawn(async move |this, cx| {
            let (request, ink) = work.await;
            let _ = this.update(cx, |editor, cx| {
                editor.text_preview.busy = false;
                if editor.text_preview.wanted.as_ref() == Some(&request) {
                    editor.text_preview.ink = ink;
                    cx.notify();
                } else {
                    editor.render_text_preview(cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn inline_preview(
        &mut self,
        text: SharedString,
        outline_width: Pixels,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.text_tool != Tool::Text
            || self.session_cancel.cancelled()
            || text.len() > snip_core::annotation::MAX_TEXT_PREVIEW_BYTES
            || text.is_ascii()
        {
            self.clear_text_preview(cx);
            return None;
        }
        let request = Request {
            text,
            width: self.width,
            color: self.color,
            limit: self.rendered.dimensions(),
        };
        if self.text_preview.wanted.as_ref() != Some(&request) {
            self.clear_text_preview(cx);
            self.text_preview.wanted = Some(request);
            self.render_text_preview(cx);
        }
        let layer = self.text_preview.ink.clone()?;
        let editor = cx.weak_entity();
        let field = self.text.clone();
        let color = rgba(u32::from_be_bytes(self.color)).into();
        let scale = self.scale;
        let clip = Bounds::new(self.origin, self.view_size);
        // fontdue rounds individual advances up. Keep long mixed-script
        // lines inside the editable frame, without stretching short lines.
        let sx = scale.min(f32::from(outline_width) / (layer.offset.x + layer.size.x).max(1.));
        Some(
            canvas(
                |_, _, _| (),
                move |bounds, _, w, cx| {
                    let dest = Bounds::new(
                        bounds.origin + point(px(layer.offset.x * sx), px(layer.offset.y * scale)),
                        size(px(layer.size.x * sx), px(layer.size.y * scale)),
                    );
                    if let Err(err) = w.paint_image(
                        clip,
                        dest,
                        Default::default(),
                        layer.texture.clone(),
                        0,
                        false,
                    ) {
                        tracing::warn!("文字预览绘制失败: {err}");
                        // Fall back to native glyphs for this request without
                        // re-queuing an upload on every subsequent paint.
                        cx.defer(move |cx| {
                            let _ = editor.update(cx, |v, cx| {
                                if v.text_preview.ink.as_ref().is_some_and(|current| {
                                    Arc::ptr_eq(&current.texture, &layer.texture)
                                }) {
                                    v.text_preview.ink = None;
                                    app::retire_texture(v.texture_window, layer.texture, cx);
                                    cx.notify();
                                }
                            });
                        });
                        return;
                    }
                    // GPUI normally uses the glyph color for this underline.
                    // Convert only the IME range; field bounds are already in
                    // window coordinates and include the current scroll offset.
                    let marked = field.update(cx, |input, cx| {
                        let range = input.marked_text_range(w, cx)?;
                        let text = input.text();
                        let bytes = text.offset_utf16_to_offset(range.start)
                            ..text.offset_utf16_to_offset(range.end);
                        input.range_to_bounds(&bytes)
                    });
                    if let Some(b) = marked.filter(|b| b.size.width > px(0.)) {
                        w.paint_underline(
                            point(b.left(), b.bottom() - px(2.)),
                            b.size.width,
                            &UnderlineStyle {
                                color: Some(color),
                                thickness: px(1.),
                                wavy: false,
                            },
                        );
                    }
                },
            )
            .absolute()
            .inset_0()
            .size_full()
            .into_any_element(),
        )
    }
}
