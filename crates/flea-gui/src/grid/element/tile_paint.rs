//! Tile contents draw inside the grid's shared paint layer.
use super::super::{Drawn, GridElement, GridState, Ink};
use super::{
    caption_line,
    ground::{baseline, bounds_of, caption_baseline},
    CUT,
};
use crate::window::glass::producers::{self, RowMarks};
use gpui::{point, px, App, ContentMask, Corners, Pixels, TransformationMatrix, Window};

impl GridElement {
    pub(super) fn paint_tile(
        &self,
        state: &GridState,
        drawn: &Drawn,
        origin: gpui::Point<Pixels>,
        inks: (&Ink, Option<RowMarks>, &mut crate::palette::RowIcons),
        window: &mut Window,
        cx: &App,
    ) {
        let (ink, marks, icons) = inks;
        let selected = drawn.selected && self.focus.selection_fill().is_none();
        let frame_ink = if selected {
            ink.selection.icon
        } else {
            marks.map_or_else(
                || producers::text_ink(ink.muted_frame, window, cx),
                |marks| marks.muted_frame,
            )
        };
        let Some(layout) = state.layout.as_ref() else {
            panic!("prepaint laid the grid out");
        };
        let cut = drawn.clip.as_ref().is_some_and(|clip| clip.cut);
        let dim = if cut { CUT } else { 1. };
        if let (Some(image), Some(picture)) = (&drawn.image, drawn.picture) {
            let at = bounds_of(origin, picture);
            let painted = window
                .paint_image(at, at, Corners::default(), image.clone(), 0, false)
                .is_ok();
            if let Some(pictures) = self.decor.pictures() {
                pictures.record_paint(drawn.listing, at, window, painted);
            }
        } else {
            let (key, data) = drawn.language.clone().unwrap_or_else(|| {
                drawn
                    .tile
                    .as_ref()
                    .map_or(crate::row::marks::Mark::File, |tile| tile.mark)
                    .svg()
            });
            let slot = bounds_of(origin, layout.mark(drawn.slot));
            let mark_ink = if selected {
                ink.selection.file_icon(cut)
            } else {
                let role = if drawn.cursor || drawn.selected {
                    marks.map_or(ink.foreground, |marks| marks.active)
                } else {
                    frame_ink
                };
                let wash = super::plate(drawn, ink, self.focus.focused());
                let drop = (drawn.drop.is_some() && !drawn.selected)
                    .then(|| ink.accent.opacity(crate::list::CURSOR_WASH));
                icons
                    .on(role.opacity(dim), wash, drop)
                    .prepare(slot, window)
            };
            if window
                .paint_svg(
                    slot,
                    key.clone(),
                    Some(data),
                    TransformationMatrix::unit(),
                    mark_ink,
                    cx,
                )
                .is_ok()
                && self.held.row(drawn.listing).is_some()
            {
                state
                    .language_paint
                    .borrow_mut()
                    .push(crate::row::language_capture::Painted {
                        index: drawn.listing,
                        key,
                        data,
                        ink: mark_ink,
                        slot,
                        label_x: f32::from(origin.x) + drawn.caption.x,
                        cursor: drawn.cursor,
                        hovered: drawn.hovered,
                        cut,
                        opacity: mark_ink.a,
                    });
            }
        }
        let Some(tile) = drawn.tile.as_ref().filter(|_| !drawn.editing) else {
            return;
        };
        let name_ink = ink.name(self.held.row(drawn.listing), drawn, window, cx);
        let line = layout.metrics.caption_line;
        let caption = bounds_of(origin, drawn.caption);
        window.with_content_mask(Some(ContentMask { bounds: caption }), |window| {
            for at in 0..tile.lines.len().min(drawn.lines) {
                let Some(shaped) = caption_line(state, drawn, at) else {
                    panic!("prepared caption line");
                };
                let (run, centred) = (&shaped.run, shaped.centred);
                let top = caption.origin.y + px(at as f32 * line);
                let x = caption.origin.x + px((drawn.caption.width - centred) / 2.);
                let _ = window.paint_glyph_run(
                    point(x, caption_baseline(run, top, window)),
                    run,
                    name_ink,
                );
            }
        });
        super::super::tags::paint(self.held.row(drawn.listing), drawn, origin, window, cx);
        if let (Some(clip), Some(mark)) = (&drawn.clip, drawn.clip_bounds(state)) {
            #[cfg(test)]
            crate::bfx_cols_tests::record_mark(&clip.key, bounds_of(origin, mark));
            #[cfg(test)]
            crate::window::glass::record_clipboard_mark(drawn.listing, &clip.key, frame_ink);
            let _ = window.paint_svg(
                bounds_of(origin, mark),
                clip.key.clone(),
                Some(clip.svg),
                TransformationMatrix::unit(),
                frame_ink,
                cx,
            );
        }
        if let (Some(kind), Some(labels)) = (drawn.drop, state.shaped_labels.as_ref()) {
            let run = &labels[kind as usize];
            let top = caption.origin.y + px(line);
            let x = caption.origin.x + (caption.size.width - run.line().width) / 2.;
            let accent = if drawn.selected {
                ink.selection.ink
            } else {
                producers::drop_caption(ink.accent, window, cx)
            };
            #[cfg(test)]
            crate::window::glass::record_drop_caption(accent);
            let _ = window.paint_glyph_run(point(x, baseline(run, top, line, window)), run, accent);
        }
    }
}
