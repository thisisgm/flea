use super::*;
use gpui::Render;

impl ArchiveView {
    fn paint(
        &mut self,
        bounds: Bounds<Pixels>,
        frame: Option<&Frame>,
        window: &mut Window,
        cx: &gpui::App,
    ) {
        self.painted.set(self.painted.get() + 1);
        self.selection.spans.clear();
        let Some(frame) = frame else { return };
        let (m, p) = (&self.metrics, self.palette);
        let left = bounds.origin.x + px(m.inset);
        let mut y = bounds.origin.y + px(m.inset);
        let mut id = 0;
        let mut text = |run: &GlyphRun,
                        x: Pixels,
                        top: Pixels,
                        height: Pixels,
                        ink: Hsla,
                        window: &mut Window| {
            let line = run.line();
            let baseline =
                window.pixel_snap(top + (height - line.ascent - line.descent) / 2. + line.ascent);
            let band = Bounds::new(point(x, top), size(line.width.max(px(1.)), height));
            self.selection.span(id, 0, run, band, bounds);
            if let (Some(span), Some(chunk)) = (
                self.selection.spans.last_mut(),
                self.selection.chunks.get(&id),
            ) {
                span.end_byte = Some(chunk.text().trim_end_matches('\n').len());
            }
            self.selection
                .draw(id, run, point(x, baseline), ink, window, cx);
            id += 1;
            #[cfg(test)]
            ink_tests::record(ink);
        };
        let hidden_ink = |window: &Window| {
            if self.column {
                crate::window::glass::producers::listing_hidden_name(
                    p.muted,
                    p.background,
                    window,
                    cx,
                )
            } else {
                // Quick Look draws on the solid surface palette rather than translucent column glass.
                crate::palette::hidden_name_ink(p.muted, p.background)
            }
        };
        if let Some(name) = &frame.name {
            let height = m.name * 1.3;
            let ink = if self.hidden {
                hidden_ink(window)
            } else {
                p.foreground
            };
            text(&name.run, left, y, height, ink, window);
            y += height + px(m.gap);
        }
        if let Some(line) = &frame.line {
            let height = m.caption * 1.3;
            text(&line.run, left, y, height, p.muted, window);
            y += height + px(m.gap);
        }
        let row = px(m.row);
        let glyph = px(m.glyph);
        for entry in &frame.rows {
            let (key, data) = if entry.dir {
                &self.folder_mark
            } else {
                &self.file_mark
            };
            let mark = Bounds::new(point(left, y + (row - glyph) / 2.), size(glyph, glyph));
            let _ = window.paint_svg(
                mark,
                key.clone(),
                Some(*data),
                TransformationMatrix::unit(),
                p.muted_frame,
                cx,
            );
            let ink = if entry.hidden {
                hidden_ink(window)
            } else {
                p.muted
            };
            text(
                &entry.text.run,
                left + glyph + px(m.gap),
                y,
                row,
                ink,
                window,
            );
            y += row;
        }
        if let Some(more) = &frame.more {
            text(
                &more.run,
                left,
                y,
                row,
                p.muted.opacity(m.more_opacity),
                window,
            );
        }
    }
}

impl Render for ArchiveView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (laid, painted) = (cx.entity(), cx.entity());
        input::selectable(cx, |view| &mut view.selection, Self::select_all_text)
            .size_full()
            .child(
                canvas(
                    move |bounds, window, cx| {
                        laid.update(cx, |view, _| view.layout(bounds, window))
                    },
                    move |bounds, frame, window, cx| {
                        window.with_content_mask(Some(ContentMask { bounds }), |window| {
                            painted.update(cx, |view, cx| {
                                view.paint(bounds, frame.as_deref(), window, cx)
                            })
                        })
                    },
                )
                .size_full(),
            )
    }
}
