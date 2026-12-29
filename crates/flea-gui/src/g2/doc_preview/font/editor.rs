//! The editor stays fixed while syntax images slide through its text area.
use super::*;
use gpui::{quad, BorderStyle, Edges};

pub(super) fn title_height(ratio: f32) -> f32 {
    22. * ratio
}

pub(super) fn padding(ratio: f32) -> f32 {
    8. * ratio
}

pub(super) fn min_width(column: bool, variant: usize, em: f32, ratio: f32) -> f32 {
    // Allow for the longest example, even before the remaining languages arrive.
    let columns = if !column && variant == 0 { 44. } else { 30. };
    columns * 0.6 * em + (4. * em).max(48. * ratio)
}

impl Placed {
    pub(super) fn prepare_editor(&mut self, metrics: &Metrics, window: &Window) {
        if self.code.is_some() {
            if self.title_height >= metrics.caption {
                self.titles = font::EXAMPLES
                    .iter()
                    .map(|name| shape::glyphs(window, name, &metrics.font, metrics.caption))
                    .collect();
            } else {
                self.title_height = px(0.);
            }
            self.numbers = (1..=font::CODE_ROWS[self.variant])
                .map(|n| shape::glyphs(window, &n.to_string(), &metrics.font, metrics.caption))
                .collect();
        }
    }
}

impl FontView {
    pub(in crate::g2::doc_preview::font) fn paint_filename(
        &self,
        outer: Bounds<Pixels>,
        index: usize,
        offset: f32,
        window: &mut Window,
    ) {
        let Some((_, placed)) = &self.placed else {
            return;
        };
        let Some(run) = placed.titles.get(index) else {
            return;
        };
        let line = run.line();
        let title = Bounds::new(outer.origin, size(outer.size.width, placed.title_height));
        let x = title.center().x - line.width / 2. + px(offset);
        let y = title.center().y + (line.ascent - line.descent) / 2.;
        let at = point(window.pixel_snap(x), window.pixel_snap(y));
        window.with_content_mask(Some(ContentMask { bounds: title }), |window| {
            let _ = window.paint_glyph_run(at, run, self.theme.muted);
        });
    }

    pub(in crate::g2::doc_preview::font) fn editor_text(
        &self,
        outer: Bounds<Pixels>,
        image: &RenderImage,
        frame: usize,
        window: &Window,
    ) -> (Bounds<Pixels>, Bounds<Pixels>) {
        let ratio = self.theme.size_ratio as f32;
        let mut body = outer;
        if let Some((_, placed)) = &self.placed {
            body.origin.y += placed.title_height;
            body.size.height -= placed.title_height;
        }
        let pad = px(padding(ratio)).min(body.size.height / 4.);
        let mut inner = body.inset(pad);
        let gutter = (self.metrics.caption * 2.5).min(inner.size.width / 4.);
        inner.origin.x += gutter;
        inner.size.width -= gutter;
        let dimensions = image.size(frame);
        let (w, h) = (dimensions.width.0 as f32, dimensions.height.0 as f32);
        let fit = (1. / window.scale_factor())
            .min(f32::from(inner.size.width) / w)
            .min(f32::from(inner.size.height) / h);
        let extent = size(px(w * fit), px(h * fit));
        let at = point(
            window.pixel_snap(inner.left()),
            window.pixel_snap(inner.center().y - extent.height / 2.),
        );
        (inner, Bounds::new(at, extent))
    }

    pub(super) fn paint_editor(&self, origin: Point<Pixels>, window: &mut Window) {
        let Some((_, placed)) = &self.placed else {
            return;
        };
        let Some(rect) = placed.code else { return };
        let Some((image, _)) = self.examples.images.get(self.examples.index) else {
            return;
        };
        let outer = Bounds::new(origin + rect.origin, rect.size);
        let muted = self.theme.muted;
        window.paint_quad(quad(
            outer,
            self.editor_radius
                .min(outer.size.width / 2.)
                .min(outer.size.height / 2.),
            muted.opacity(0.07),
            Edges::all(px(1. / window.scale_factor())),
            muted.opacity(0.42),
            BorderStyle::Solid,
        ));
        if placed.title_height > px(0.) {
            let hairline = px(1. / window.scale_factor());
            let divider = Bounds::new(
                point(outer.left() + hairline, outer.top() + placed.title_height),
                size(outer.size.width - 2. * hairline, hairline),
            );
            window.paint_quad(gpui::fill(divider, muted.opacity(0.25)));
        }
        let (_, text) = self.editor_text(outer, image, placed.variant, window);
        let row = text.size.height / font::CODE_ROWS[placed.variant] as f32;
        if row < self.metrics.caption {
            return;
        }
        for (i, number) in placed.numbers.iter().enumerate() {
            let line = number.line();
            let x = text.left() - self.metrics.caption * 1.25 - line.width;
            let y = text.top() + row * (i as f32 + 0.5) + (line.ascent - line.descent) / 2.;
            let at = point(window.pixel_snap(x), window.pixel_snap(y));
            let _ = window.paint_glyph_run(at, number, muted);
        }
    }
}
