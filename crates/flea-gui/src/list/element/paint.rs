//! The list draws row plates and viewport-cached text in one masked paint pass.
use super::{loading_bar, paint_line, paint_mark, Frame, ListElement};
use crate::{
    list::{self, columns::Column, MATCH_WASH},
    palette::Theme,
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
        frame: &mut Frame,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Frame {
            mut palette,
            text,
            metrics,
            layout,
            row_width,
            caption,
            ..
        } = *frame;
        palette.selection = text.selection;
        let mark_palette = palette.mark_inks(window, cx);
        let plane = producers::color(producers::Producer::Listing, palette.background, window, cx);
        let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
        let mut icons = crate::palette::RowIcons::new(plane, theme.surface);
        let state = self.state.borrow();
        let view = &state.view;
        let left = bounds.origin.x;
        let row = metrics.row;
        let grow = state.drawn.grow;
        // Snap scroll_y to device pixels so smooth scrolling avoids subpixel glyph cache misses.
        let scroll_y = f32::from(window.pixel_snap(px(self.scroll_y)));
        let top_of = |at: usize| bounds.origin.y + px(grow.top(at, row) - scroll_y);
        let focused = self.states.focused && !cx.has_active_drag();
        let quiet_pane = view.dual && !focused;
        let row_wash = |row: crate::list::RowState| {
            if quiet_pane && row.selected && !row.drop_target {
                Some(palette.controls.quiet_row)
            } else if quiet_pane && row.cursor && !row.drop_target {
                Some(palette.controls.quiet_cursor)
            } else {
                row.wash(&palette, focused)
            }
        };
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
                    let wash = row_wash(s);
                    if let Some(wash) = wash {
                        let colors = palette.controls;
                        if s.drop_target {
                            crate::palette::Selection::paint_row(
                                plane,
                                ground,
                                wash,
                                Some((
                                    Bounds::new(ground.origin, size(px(2.), height)),
                                    palette.accent_frame,
                                )),
                                window,
                            );
                        } else if s.cursor
                            && !s.renaming
                            && self.states.cursor_edge == crate::controls::CursorEdge::Visible
                            && self.states.drop_target.is_none()
                        {
                            if quiet_pane {
                                crate::controls::paint_plate(
                                    ground,
                                    wash,
                                    self.states.corner,
                                    window,
                                );
                                let mut edge = ground;
                                edge.origin.x += px(3.);
                                crate::controls::paint_edge(edge, colors.quiet, window);
                            } else {
                                let strong = focused && self.states.renaming.is_none();
                                crate::controls::paint_cursor(
                                    ground,
                                    plane,
                                    wash,
                                    colors,
                                    strong,
                                    self.states.corner,
                                    window,
                                );
                            }
                        } else {
                            crate::controls::paint_plate(ground, wash, self.states.corner, window);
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
                    if prepared.washes.is_empty() || !s.washes_run(view.searching) {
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
                    for &(run_start, run_end) in &prepared.washes {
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
                window.paint_layer(|window| {
                    for shown in &state.visible {
                        let lifted = shown.state.lifted();
                        let top = top_of(shown.view);
                        let origin = (left, top, self.held.row(shown.index));
                        checks_painted += list::picker::paint_check(
                            shown, view, metrics, palette, origin, window, cx,
                        );
                        let wash = row_wash(shown.state);
                        let ink = list::picker::mark_ink(
                            shown,
                            view,
                            mark_palette,
                            &self.states,
                            &mut icons,
                            wash,
                        );
                        let cut_ground = (shown.clip == Some(crate::row::marks::ClipMark::Cut))
                            .then(|| wash.map_or(plane, |wash| plane.blend(wash)));
                        let (marks, pictures) = list::picker::paint_icon(
                            shown,
                            (view, metrics),
                            ink,
                            cut_ground,
                            frame.cut_pictures.get_mut(&shown.index),
                            origin,
                            f32::from(left) + layout.name.x,
                            window,
                            cx,
                        );
                        marks_painted += marks;
                        pictures_painted += pictures;
                        let Some(prepared) = &shown.prepared else {
                            continue;
                        };
                        let meta = if quiet_pane && (shown.state.selected || shown.state.cursor) {
                            palette.controls.muted
                        } else if shown.state.selected {
                            text.selection.ink
                        } else if lifted || view.picker.is_some() {
                            text.foreground
                        } else {
                            text.metadata
                        };
                        if shown.state.drop_target {
                            continue;
                        }
                        let (recent, created_recent) = view
                            .today
                            .and_then(|today| {
                                self.held.row(shown.index).map(|facts| (today, facts))
                            })
                            .map_or((false, false), |(today, facts)| {
                                (
                                    layout.shown(Column::Date)
                                        && view
                                            .date_stamp(facts)
                                            .is_some_and(|stamp| format::is_recent(stamp, today)),
                                    layout.shown(Column::Created)
                                        && facts
                                            .birth
                                            .is_some_and(|stamp| format::is_recent(stamp, today)),
                                )
                            });
                        for (column, line) in [
                            (Column::Mode, &prepared.mode),
                            (Column::Size, &prepared.size),
                            (Column::Date, &prepared.date),
                            (Column::Created, &prepared.created),
                            (Column::Kind, &prepared.kind),
                        ] {
                            let Some(cell) = layout.cell(column) else {
                                continue;
                            };
                            let x = match column {
                                Column::Size | Column::Date | Column::Created | Column::Kind => {
                                    left + px(cell.right()) - line.line().width
                                }
                                Column::Mode => left + px(cell.x),
                            };
                            let ink = if !lifted
                                && ((column == Column::Date && recent)
                                    || (column == Column::Created && created_recent))
                            {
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
                            let ink = if quiet_pane && (shown.state.selected || shown.state.cursor)
                            {
                                palette.controls.muted
                            } else if shown.state.selected && text.selection.custom {
                                text.selection.ink
                            } else if shown.state.cursor && focused {
                                palette.controls.bright
                            } else if shown.state.selected {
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
        if let Some(draw) = self
            .search_feedback
            .as_ref()
            .filter(|_| state.visible.iter().any(|row| row.prepared.is_some()))
        {
            draw.painted(cx);
        }
    }
}
