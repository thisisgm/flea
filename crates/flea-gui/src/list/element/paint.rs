//! The list draws row plates and viewport-cached text in one masked paint pass.
use super::{loading_bar, paint_line, paint_mark, Frame, ListElement};
use crate::{
    list::{self, columns::Column, CURSOR_WASH, GREY_CURSOR, HOVER, MATCH_WASH},
    palette::{Selection, Theme},
    row::format,
    window::glass::producers,
};
use gpui::{fill, point, px, size, App, Bounds, ContentMask, Pixels, Window};

// Row.qml's loading bar draws at a fifth of the muted frame.
const LOADING: f32 = 0.2;

impl ListElement {
    pub(super) fn paint_rows(
        &mut self,
        bounds: Bounds<Pixels>,
        frame: Frame,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Frame {
            palette,
            text,
            metrics,
            layout,
            row_width,
            caption,
        } = frame;
        let mut mark_palette = palette.mark_inks(window, cx);
        mark_palette.selection = text.selection;
        let plane = producers::color(producers::Producer::Listing, palette.background, window, cx);
        let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
        let state = self.state.borrow();
        state.language_paint.borrow_mut().clear();
        let view = &state.view;
        let left = bounds.origin.x;
        let row = metrics.row;
        let grow = state.drawn.grow;
        // Snap scroll_y to device pixels so smooth scrolling avoids subpixel glyph cache misses.
        let scroll_y = f32::from(window.pixel_snap(px(self.scroll_y)));
        let top_of = |at: usize| bounds.origin.y + px(grow.top(at, row) - scroll_y);
        let focused = self.states.focused;
        crate::window::glass::producers::paint(
            crate::window::glass::producers::Producer::Listing,
            bounds,
            palette.background,
            window,
            cx,
        );
        window.with_content_mask(
            Some(ContentMask {
                bounds: state.drawn.mask,
            }),
            |window| {
                for shown in &state.visible {
                    let top = top_of(shown.view);
                    let height = px(grow.height(shown.view, row));
                    let ground = Bounds::new(point(left, top), size(bounds.size.width, height));
                    let s = shown.state;
                    let wash = if s.selected {
                        Some(text.selection.fill)
                    } else if s.drop_target || (s.cursor && focused) {
                        Some(palette.accent.opacity(CURSOR_WASH))
                    } else if s.cursor {
                        Some(palette.foreground.opacity(GREY_CURSOR))
                    } else if s.hover_lit {
                        Some(palette.foreground.opacity(HOVER))
                    } else {
                        None
                    };
                    let contrast_edge = theme.high_contrast && (s.cursor || s.selected);
                    let accent_edge = s.drop_target || (s.cursor && focused) || contrast_edge;
                    let stroke = (accent_edge || (s.cursor && s.selected)).then(|| {
                        let width = if contrast_edge && s.cursor && s.selected {
                            metrics.edge * 2.
                        } else {
                            metrics.edge
                        };
                        let x = left + Selection::cursor_inset(view.dual);
                        let at = Bounds::new(point(x, top), size(px(width), px(row)));
                        let ink = if accent_edge {
                            palette.accent_frame
                        } else {
                            palette.muted_frame
                        };
                        (at, ink)
                    });
                    if let Some(wash) = wash {
                        if view.picker.is_some() {
                            window.paint_quad(fill(ground, wash));
                            if let Some((at, ink)) = stroke {
                                window.paint_quad(fill(at, ink));
                            }
                        } else {
                            Selection::paint_row(plane, ground, wash, stroke, window);
                            if s.selected {
                                text.selection
                                    .marker(ground.origin, metrics.pad, row, window);
                            }
                        }
                    }
                    let Some(prepared) = &shown.prepared else {
                        window.paint_quad(fill(
                            loading_bar(left, top, &metrics, row_width, caption),
                            palette.muted_frame.opacity(LOADING),
                        ));
                        continue;
                    };
                    // At rest each matched stretch sits on the accent wash; the cursor row draws it bold instead.
                    if prepared.letters.is_empty() || !s.washes_run(view.searching) {
                        continue;
                    }
                    let line = prepared.name.line();
                    let step = self
                        .held
                        .row(shown.index)
                        .map_or(0., |row| list::outline::indent(row, &metrics));
                    let x = left + px(layout.name.x + step);
                    let limit = left + px(layout.name.x + layout.name.width);
                    let height = line.ascent + line.descent;
                    let y = top + (px(row) - height) / 2.;
                    for &letters in &prepared.letters {
                        let Some((run_start, run_end)) =
                            crate::g2::file_search::run::wash_span(line, Some(letters), false)
                        else {
                            continue;
                        };
                        let from = (x + run_start).min(limit);
                        let to = (x + run_end).min(limit);
                        window.paint_quad(fill(
                            Bounds::from_corners(point(from, y), point(to, y + height)),
                            if s.selected {
                                text.selection.matched
                            } else {
                                palette.accent.opacity(MATCH_WASH)
                            },
                        ));
                    }
                }
                // One layer for every mark and glyph, so the scene orders the whole list once rather than once a line.
                let (
                    mut marks_painted,
                    mut cells_painted,
                    mut pictures_painted,
                    mut checks_painted,
                ) = (0, 0, 0, 0);
                window.paint_layer(bounds, |window| {
                    for shown in &state.visible {
                        let lifted = shown.state.lifted();
                        let top = top_of(shown.view);
                        let origin = (left, top, self.held.row(shown.index));
                        checks_painted += list::picker::paint_check(
                            shown, view, metrics, palette, origin, window, cx,
                        );
                        let ink = list::picker::mark_ink(shown, view, mark_palette, &self.states);
                        let (marks, pictures) = list::picker::paint_icon(
                            shown,
                            (view, metrics),
                            ink,
                            origin,
                            (&state.language_paint, f32::from(left) + layout.name.x),
                            window,
                            cx,
                        );
                        marks_painted += marks;
                        pictures_painted += pictures;
                        let Some(prepared) = &shown.prepared else {
                            continue;
                        };
                        let meta = if shown.state.selected {
                            text.selection.ink
                        } else if lifted || view.picker.is_some() {
                            text.foreground
                        } else {
                            text.metadata
                        };
                        if shown.state.drop_target {
                            continue;
                        }
                        let recent = view.today.zip(self.held.row(shown.index)).is_some_and(
                            |(today, facts)| {
                                view.date_stamp(facts)
                                    .is_some_and(|stamp| format::is_recent(stamp, today))
                            },
                        );
                        for (column, line) in [
                            (Column::Mode, &prepared.mode),
                            (Column::Size, &prepared.size),
                            (Column::Date, &prepared.date),
                            (Column::Kind, &prepared.kind),
                        ] {
                            let Some(cell) = layout.cell(column) else {
                                continue;
                            };
                            let x = match column {
                                Column::Size | Column::Date | Column::Kind => {
                                    left + px(cell.right()) - line.line().width
                                }
                                Column::Mode => left + px(cell.x),
                            };
                            let ink = if column == Column::Date && recent && !lifted {
                                text.foreground
                            } else {
                                meta
                            };
                            paint_line(line, x, top, row, ink, window);
                            cells_painted += 1;
                        }
                    }
                    let names = Bounds::new(
                        point(left + px(layout.name.x), bounds.origin.y),
                        size(px(layout.name.width), bounds.size.height),
                    );
                    window.with_content_mask(Some(ContentMask { bounds: names }), |window| {
                        for shown in &state.visible {
                            let Some(prepared) = &shown.prepared else {
                                continue;
                            };
                            if shown.state.renaming {
                                continue;
                            }
                            let row_names = list::outline::name_slot(
                                names,
                                self.held.row(shown.index),
                                &metrics,
                            );
                            let ink = if shown.state.selected {
                                text.selection.ink
                            } else {
                                text.name(prepared.ink, shown.state.lifted())
                            };
                            let line = shown.name_line_for(prepared);
                            let name_mask = ContentMask {
                                bounds: shown.name_slot(row_names, &metrics),
                            };
                            if name_mask.bounds == names {
                                paint_line(
                                    line,
                                    row_names.origin.x,
                                    top_of(shown.view),
                                    row,
                                    ink,
                                    window,
                                );
                            } else {
                                window.with_content_mask(Some(name_mask), |window| {
                                    paint_line(
                                        line,
                                        row_names.origin.x,
                                        top_of(shown.view),
                                        row,
                                        ink,
                                        window,
                                    );
                                });
                            }
                            if view.searching && f32::from(prepared.location.line().width) > 0. {
                                let x = row_names.origin.x
                                    + prepared.name.line().width
                                    + px(metrics.gap);
                                let caption_ink = if shown.state.lifted() {
                                    ink
                                } else {
                                    text.metadata
                                };
                                paint_line(
                                    &prepared.location,
                                    x,
                                    top_of(shown.view),
                                    row,
                                    caption_ink,
                                    window,
                                );
                            }
                        }
                    });
                    list::tags::paint(&state, &self.held, bounds, &theme, window);
                    list::git::paint(&state, &self.held, bounds, &theme, window);
                    // RowDropTarget.qml: the label is an accent caption at the row's right padding, in place of the hidden cells.
                    if let (Some((index, caption)), Some(line)) =
                        (state.drawn.drop, &state.drop_line)
                    {
                        let ink = if self.states.row(index, self.held.listing).selected {
                            text.selection.ink
                        } else {
                            crate::window::glass::producers::drop_caption(
                                palette.accent,
                                window,
                                cx,
                            )
                        };
                        #[cfg(test)]
                        crate::window::glass::record_drop_caption(ink);
                        paint_line(
                            &line.run,
                            caption.origin.x,
                            caption.origin.y,
                            row,
                            ink,
                            window,
                        );
                    }
                    // The clip mark occupies the reserved strip, one pixel above the row's centre line.
                    for shown in &state.visible {
                        let Some(clip) = shown.clip else {
                            continue;
                        };
                        if shown.state.renaming || view.searching {
                            continue;
                        }
                        let name = Bounds::new(
                            point(names.origin.x, top_of(shown.view)),
                            size(names.size.width, px(row)),
                        );
                        let name =
                            list::outline::name_slot(name, self.held.row(shown.index), &metrics);
                        let Some(mark) = shown.clip_bounds(name, &metrics) else {
                            continue;
                        };
                        let (key, data) = clip.svg();
                        let ink = if shown.state.selected && view.picker.is_none() {
                            text.selection.icon
                        } else {
                            mark_palette.muted_frame
                        };
                        #[cfg(test)]
                        crate::window::glass::record_clipboard_mark(shown.index, &key, ink);
                        paint_mark(key, data, mark.origin, metrics.clip, ink, window, cx);
                    }
                });
                state.painted_marks.set(marks_painted);
                state.painted_cells.set(cells_painted);
                state.painted_pictures.set(pictures_painted);
                state.painted_checks.set(checks_painted);
            },
        );
        if let Some(draw) = &self.search_feedback {
            draw.painted(&state.visible, cx);
        }
    }
}
