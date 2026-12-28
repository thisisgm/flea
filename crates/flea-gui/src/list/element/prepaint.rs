//! Resolves the painted viewport and prepares its row contents.
use super::*;
use crate::{
    list::{
        columns::Column,
        outline,
        row_text::{bold_name, prepare_cached, PrepareEnv},
        Drawn, CACHE_SCREENS,
    },
    palette::Theme,
    row::{
        cache::{Extra, Shaping},
        marks::ClipMark,
    },
};

impl ListElement {
    pub(super) fn prepaint_rows(
        &mut self,
        bounds: Bounds<Pixels>,
        accessible: &mut accessibility::Accessible,
        window: &mut Window,
        cx: &mut App,
    ) -> Frame {
        let mut state = self.state.borrow_mut();
        let (metrics, _, layout) = state.layout(f32::from(bounds.size.width), window);
        let height = f32::from(bounds.size.height);
        let drawn_total = self
            .shown
            .as_ref()
            .map_or(self.held.total, |rows| rows.len());
        if let Some(reveal) = self.reveal {
            match reveal {
                Reveal::Contain(at) => {
                    let top = at as f32 * metrics.row;
                    if top < self.scroll_y {
                        self.scroll_y = top;
                    } else if height > 0. && top + metrics.row > self.scroll_y + height {
                        self.scroll_y = top + metrics.row - height;
                    }
                }
                Reveal::Within { at, first, last } => {
                    let mut min_scroll = first as f32 * metrics.row;
                    if first > 0 && (min_scroll / metrics.row).floor() < first as f32 {
                        min_scroll = min_scroll.next_up();
                    }
                    let mut max_scroll = if height > 0. {
                        ((last + 1) as f32 * metrics.row - height).max(min_scroll)
                    } else {
                        min_scroll
                    };
                    if height > 0.
                        && max_scroll > min_scroll
                        && ((max_scroll + height) / metrics.row).ceil() as usize > last + 1
                    {
                        max_scroll = max_scroll.next_down().max(min_scroll);
                    }
                    if let Some(at) = at {
                        let top = at as f32 * metrics.row;
                        if top < self.scroll_y {
                            self.scroll_y = top;
                        } else if height > 0. && top + metrics.row > self.scroll_y + height {
                            self.scroll_y = top + metrics.row - height;
                        }
                        self.scroll_y = self.scroll_y.clamp(min_scroll, max_scroll);
                    } else {
                        self.scroll_y = min_scroll;
                    }
                }
                Reveal::Clamp => {}
            }
            if height > 0. {
                self.scroll_y = self
                    .scroll_y
                    .clamp(0., (drawn_total as f32 * metrics.row - height).max(0.));
            }
        }
        let advance = state.advance(window);
        let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
        let palette = state.palette(window, theme);
        state.drawn_cursor = self.states.cursor;
        state.drawn_focused = self.states.focused;
        state.drawn_rows = Rc::clone(&self.held);
        state.drawn_filter = self.shown.clone();
        let held = &*self.held;
        let ListState {
            typeface,
            rows,
            visible,
            view,
            drawn,
            blank,
            drop_line,
            pictures,
            ..
        } = &mut *state;
        let shaping = Shaping {
            listing: held.listing,
            font: typeface.font.clone(),
            body: typeface.body,
            caption: typeface.caption,
            name_cells: cells(layout.name.width, advance.body),
            advance: advance.body,
            clip_cells: cells(layout.name.width - metrics.gap - metrics.clip, advance.body),
            cells: Column::ALL.map(|column| {
                layout
                    .cell(column)
                    .map_or(0, |cell| cells(cell.width, advance.caption))
            }),
            scale: window.scale_factor(),
            text: view.text_revision(),
            languages: view.lang_marks,
        };
        let row_width = f32::from(bounds.size.width) - metrics.lane;
        let caption = f32::from(typeface.caption);
        // drag-cut-move: the drop caption takes the cells' place, right-aligned, and narrows the name only where it would cover it.
        let dropping = self
            .states
            .drop_target
            .filter(|_| self.states.listing == held.listing)
            .zip(self.states.drop_label.as_ref());
        let drop_box = dropping.map(|(index, label)| {
            let width = f32::from(
                DropLine::shaped(drop_line, label, &typeface.font, typeface.caption, window)
                    .line()
                    .width,
            );
            let x = row_width - metrics.pad - width;
            let room = x - metrics.gap - layout.name.x;
            // Row.qml narrows a cut name by its scissors and the caption together, so the mark stays clear of the label.
            let clipped = room - metrics.gap - metrics.clip;
            let cells = (room < layout.name.width).then(|| {
                (
                    cells(room.max(0.), advance.body),
                    cells(clipped.max(0.), advance.body),
                )
            });
            (index, x, width, cells)
        });
        // A refused rename grows its row and moves the rows below it down by the band.
        let grow = self.states.grow;
        let (first, last) = grow.span(self.scroll_y, height, metrics.row, drawn_total);
        rows.use_window(&self.held);
        rows.begin(
            &shaping,
            ((height / metrics.row).ceil() as usize).max(1) * CACHE_SCREENS,
        );
        visible.clear();
        let mut cut_pictures = foldhash::HashMap::default();
        let revision = view.mark_revision(held.listing);
        let mut loading = 0;
        // A thumbnail is filtered to the mark slot's device pixels, the side crate::list::picker::paint_icon draws it at.
        let side = if view.dual {
            metrics.mark
        } else {
            metrics.slot
        };
        let slot_pixels = (side * window.scale_factor()).ceil() as u32;
        let mut row_icons =
            crate::g2::plugins::custom_icons::Frame::new(self.icon_path.as_deref(), cx);
        let mut row_emblems =
            crate::g2::plugins::emblems::Frame::new(self.icon_path.as_deref(), cx);
        for view_at in first..last.max(first) {
            let index = self.shown.as_ref().map_or(view_at, |rows| rows[view_at]);
            let marks = self.states.row(index, held.listing);
            let Some(facts) = held.row(index) else {
                loading += 1;
                visible.push(Shown {
                    index,
                    view: view_at,
                    prepared: None,
                    clip: None,
                    state: marks,
                    bold_match: false,
                    picture: None,
                    plugin_icon: None,
                    emblems: [None, None],
                    painted_mark: Default::default(),
                });
                continue;
            };
            if self.accessible_path.is_some() {
                self.record_accessible_row(accessible, facts, (view_at, index), marks, metrics.row);
            }
            let drop = drop_box.and_then(|(at, _, _, cells)| cells.filter(|_| at == index));
            // A held clipboard or walk is looked up once per change or per entered row, never on a still frame.
            let resolve = || {
                let clip = view.clip.mark_for(&facts.name);
                let walked = if facts.dir {
                    view.walked_for(held.listing, index)
                } else {
                    None
                };
                (
                    Extra {
                        walked,
                        clipped: clip.is_some(),
                        drop: None,
                    },
                    clip,
                )
            };
            let (prepared, _extra, clip) = rows.get_or_prepare_marked(
                index,
                facts,
                revision,
                drop,
                resolve,
                |extra, captions| {
                    // Outline indentation only changes the name and clip budgets.
                    let shaping = outline::shaping(&shaping, facts, &metrics, advance.body);
                    let env = PrepareEnv {
                        shaping: &shaping,
                        view,
                        layout: &layout,
                        blank,
                    };
                    prepare_cached(facts, extra, &env, captions, window)
                },
            );
            let bold_match =
                row_bold_match(marks, view.searching, self.jump_matches.as_deref(), index);
            if bold_match && prepared.run.is_some() {
                prepared
                    .bold
                    .get_or_init(|| bold_name(&prepared, &shaping, window));
            }
            let picture = pictures
                .lend(index, facts)
                .map(|picture| pictures.slotted(picture, slot_pixels, 1.));
            if let Some(picture) = picture.as_ref().filter(|_| clip == Some(ClipMark::Cut)) {
                let top = bounds.origin.y + px(grow.top(view_at, metrics.row))
                    - window.pixel_snap(px(self.scroll_y));
                let slot = crate::list::picker::picture_slot(
                    view,
                    metrics,
                    (bounds.origin.x, top, Some(facts)),
                );
                let element =
                    super::cut_picture::dimmed(std::sync::Arc::clone(picture), slot, window, cx);
                cut_pictures.insert(index, element);
            }
            let plugin_icon = row_icons.row(Some(facts), picture.is_some(), cx);
            let emblems = row_emblems.row(&facts.name, facts.emblems, cx);
            visible.push(Shown {
                index,
                view: view_at,
                prepared: Some(prepared),
                clip,
                state: marks,
                bold_match,
                painted_mark: Default::default(),
                // Row.qml dims a cut row's thumbnail with the rest of its mark.
                picture,
                plugin_icon,
                emblems,
            });
        }
        row_icons.queue(metrics.mark, window, cx);
        row_emblems.finish(window, cx);
        let mut text = palette.text_inks(window, cx);
        if self.states.selected.is_some() {
            text.selection = crate::palette::Selection::for_list(&palette, window, cx);
            text.marked = text.selection.fill;
        }
        *drawn = Drawn {
            bounds,
            mask: bounds,
            layout,
            metrics,
            palette: Some(text),
            scroll_y: self.scroll_y,
            listing: held.listing,
            frames: drawn.frames + 1,
            mirrored: window.layout_mirrored(),
            grow,
            drop: drop_box.map(|(index, x, width, _)| {
                let top = bounds.origin.y + px(grow.top(index, metrics.row) - self.scroll_y);
                (
                    index,
                    Bounds::new(
                        point(bounds.origin.x + px(x), top),
                        size(px(width), px(metrics.row)),
                    ),
                )
            }),
            loading,
            count: drawn_total,
        };
        // The probe reads this frame's rows, so it runs after the visible rows are rebuilt above.
        crate::visual::geometry::rows(&state, bounds, self.scroll_y, metrics.row, window);
        Frame {
            cut_pictures,
            palette,
            text,
            metrics,
            layout,
            row_width,
            caption,
        }
    }
}

fn row_bold_match(
    marks: crate::list::RowState,
    searching: bool,
    jump_matches: Option<&[usize]>,
    index: usize,
) -> bool {
    if !marks.cursor {
        return false;
    }
    match jump_matches {
        Some(rows) => rows.binary_search(&index).is_ok(),
        None => searching || !marks.selected,
    }
}

#[cfg(test)]
mod tests {
    use super::row_bold_match;
    use crate::list::RowState;

    #[test]
    fn selected_jump_cursor_match_bolds_while_filter_mode_stays_unchanged() {
        let selected_cursor = RowState {
            cursor: true,
            selected: true,
            ..RowState::default()
        };
        let unselected_cursor = RowState {
            cursor: true,
            selected: false,
            ..RowState::default()
        };
        let selected_non_cursor = RowState {
            cursor: false,
            selected: true,
            ..RowState::default()
        };

        // Jump mode: a matching cursor row bolds even when selected (including lone cursor selection).
        assert!(row_bold_match(selected_cursor, false, Some(&[1, 3]), 1));
        assert!(row_bold_match(unselected_cursor, false, Some(&[1, 3]), 1));
        assert!(!row_bold_match(selected_cursor, false, Some(&[1, 3]), 2));
        assert!(!row_bold_match(
            selected_non_cursor,
            false,
            Some(&[1, 3]),
            1
        ));

        // Filter mode (jump_matches = None, searching = false): selected cursor row stays unbolded.
        assert!(!row_bold_match(selected_cursor, false, None, 1));
        assert!(row_bold_match(unselected_cursor, false, None, 1));

        // Search mode (jump_matches = None, searching = true): selected cursor row still bolds.
        assert!(row_bold_match(selected_cursor, true, None, 1));
    }
}
