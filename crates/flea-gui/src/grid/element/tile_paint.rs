//! Tile contents draw inside the grid's shared paint layer.
use super::super::{Drawn, GridElement, GridState, Ink};
use super::{
    ground::{baseline, bounds_of, caption_baseline},
    CUT,
};
use crate::grid::tile::Line;
use crate::window::glass::producers::{self, RowMarks};
use gpui::{point, px, App, ContentMask, Corners, Pixels, TransformationMatrix, Window};

fn caption_line<'a>(state: &'a GridState, drawn: &'a Drawn, at: usize) -> Option<&'a Line> {
    let plain = drawn.tile.as_ref()?.lines.get(at)?;
    Some(
        state
            .bold
            .as_ref()
            .filter(|_| drawn.bold)
            .and_then(|bold| bold.lines[at].as_ref())
            .unwrap_or(plain),
    )
}

impl GridElement {
    pub(super) fn cursor_strong(&self, cx: &App) -> bool {
        self.focus.focused() && !cx.has_active_drag() && self.overlay.renaming.is_none()
    }

    pub(super) fn cursor_edge(&self, drawn: &Drawn) -> bool {
        !self.overlay.focus_blocked
            && drawn.cursor
            && self.overlay.renaming != Some(drawn.listing)
            && self.overlay.drop.is_none()
    }

    pub(super) fn paint_match_washes(
        drawn: &Drawn,
        origin: gpui::Point<Pixels>,
        ink: &Ink,
        window: &mut Window,
    ) {
        let Some(washes) = drawn.washes.as_deref().filter(|w| !w.is_empty()) else {
            return;
        };
        let tint = if drawn.selected {
            ink.selection.matched
        } else {
            ink.accent.opacity(super::MATCH_WASH)
        };
        let lines = drawn.tile.as_deref().map(|tile| tile.lines.as_slice());
        for wash in washes {
            let at = crate::grid::geometry::Rect {
                x: drawn.caption.x + wash.x,
                y: drawn.caption.y + wash.y,
                ..*wash
            };
            let line_at = if drawn.pitch > 0. {
                (wash.y / drawn.pitch).round().max(0.) as usize
            } else {
                0
            };
            let line_bounds = lines
                .and_then(|lines| lines.get(line_at))
                .map(|line| {
                    let x = drawn.caption.x + (drawn.caption.width - line.centred) / 2.;
                    bounds_of(
                        origin,
                        crate::grid::geometry::Rect {
                            x,
                            y: drawn.caption.y + wash.y,
                            width: f32::from(line.run.line().width),
                            height: wash.height,
                        },
                    )
                })
                .unwrap_or_else(|| bounds_of(origin, drawn.caption));
            window.with_unmirrored(line_bounds, |window| {
                window.paint_quad(gpui::fill(bounds_of(origin, at), tint));
            });
        }
    }

    pub(super) fn paint_tile(
        &self,
        state: &GridState,
        drawn: &Drawn,
        origin: gpui::Point<Pixels>,
        inks: (&Ink, Option<RowMarks>, &mut crate::palette::RowIcons),
        window: &mut Window,
        cx: &mut App,
    ) {
        drawn.painted_mark.set(None);
        let (ink, marks, icons) = inks;
        let selected = drawn.selected;
        let focused = self.cursor_strong(cx);
        let frame_ink = if selected {
            ink.selection.icon
        } else {
            marks.map_or_else(
                || producers::text_ink(ink.muted_frame, window, cx),
                |marks| marks.muted_frame,
            )
        };
        let Some(layout) = state.layout.as_ref() else {
            return;
        };
        let cut = drawn.clip.as_ref().is_some_and(|clip| clip.cut);
        let dim = if cut { CUT } else { 1. };
        let mark_rect = layout.mark(drawn.slot);
        let slot = bounds_of(origin, mark_rect);
        let tile_ground = super::plate(drawn, ink, focused)
            .map_or(ink.background, |plate| ink.background.blend(plate));
        let cut_ground = cut.then_some(tile_ground);
        let painted_plugin = drawn.plugin_icon.as_ref().is_some_and(|icon| {
            crate::g2::plugins::file_icons::paint_icon(
                icon,
                mark_rect.width,
                slot,
                cut_ground,
                window,
                cx,
            )
        });
        let badge_slot = if painted_plugin {
            slot
        } else if let (Some(image), Some(picture)) = (&drawn.image, drawn.picture) {
            let at = bounds_of(origin, picture);
            let painted = window
                .paint_image(at, at, Corners::default(), image.clone(), 0, false)
                .is_ok();
            if let Some(pictures) = self.decor.pictures() {
                pictures.record_paint(drawn.listing, at, window, painted);
            }
            at
        } else {
            let (key, data) = drawn.mark_svg();
            let mark_ink = if selected {
                ink.selection.file_icon(cut)
            } else {
                let role = if drawn.cursor || drawn.selected {
                    marks.map_or(ink.foreground, |marks| marks.active)
                } else {
                    frame_ink
                };
                let wash = super::plate(drawn, ink, focused);
                let drop = (drawn.drop.is_some() && !drawn.selected)
                    .then(|| ink.accent.opacity(crate::list::CURSOR_WASH));
                icons.on(role.opacity(dim), wash, drop)
            };
            if window
                .paint_svg(
                    slot,
                    key,
                    Some(data),
                    TransformationMatrix::unit(),
                    mark_ink,
                    cx,
                )
                .is_ok()
                && self.held.row(drawn.listing).is_some()
            {
                drawn
                    .painted_mark
                    .set(Some(crate::row::language_capture::Placement {
                        ink: mark_ink,
                        slot,
                        label_x: f32::from(origin.x) + drawn.caption.x,
                    }));
            }
            slot
        };
        crate::row::emblems::paint(
            drawn.emblems,
            badge_slot,
            tile_ground,
            cut,
            crate::row::emblems::Style::TILE,
            window,
            cx,
        );
        let Some(tile) = drawn.tile.as_ref().filter(|_| !drawn.editing) else {
            return;
        };
        let name_ink = ink.name(self.held.row(drawn.listing), drawn, focused, window, cx);
        let line = layout.metrics.caption_line;
        let caption = bounds_of(origin, drawn.caption);
        let mask = bounds_of(origin, drawn.caption_clip());
        window.with_content_mask(Some(ContentMask { bounds: mask }), |window| {
            for at in 0..tile.lines.len().min(drawn.lines) {
                let Some(shaped) = caption_line(state, drawn, at) else {
                    continue;
                };
                let (run, centred) = (&shaped.run, shaped.centred);
                let top = caption.origin.y + px(at as f32 * drawn.pitch);
                let x = caption.origin.x + px((drawn.caption.width - centred) / 2.);
                let baseline = caption_baseline(run, top, window);
                #[cfg(test)]
                crate::bfx_cols_tests::record_line(run, x, baseline, name_ink);
                let _ = window.paint_glyph_run(point(x, baseline), run, name_ink);
            }
        });
        let row = self.held.row(drawn.listing);
        super::super::tags::paint(row, (layout, drawn), origin, window, cx);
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

impl Drawn {
    /// Where the caption may ink: a descender or subscript hangs under its own line, so only the cell's foot cuts it.
    pub(in crate::grid) fn caption_clip(&self) -> crate::grid::geometry::Rect {
        crate::grid::geometry::Rect {
            height: (self.cell.bottom() - self.caption.y).max(self.caption.height),
            ..self.caption
        }
    }

    fn mark_svg(&self) -> (gpui::SharedString, &'static [u8]) {
        self.language.clone().unwrap_or_else(|| {
            self.tile
                .as_ref()
                .map_or(crate::row::marks::Mark::File, |tile| tile.mark)
                .svg()
        })
    }
}

impl GridState {
    pub(crate) fn language_marks(
        &self,
    ) -> impl Iterator<Item = crate::row::language_capture::Painted> + '_ {
        self.drawn.iter().filter_map(|tile| {
            let placed = tile.painted_mark.get()?;
            let cut = tile.clip.as_ref().is_some_and(|clip| clip.cut);
            Some(placed.receipt(
                tile.listing,
                tile.mark_svg(),
                tile.cursor,
                tile.hovered,
                cut,
            ))
        })
    }

    #[cfg(test)]
    pub(crate) fn clear_language_marks(&self) {
        for tile in &self.drawn {
            tile.painted_mark.set(None);
        }
    }
}
