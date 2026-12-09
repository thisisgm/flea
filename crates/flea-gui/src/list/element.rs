//! The List Element: one custom Element for the whole pane, fixed-height rows painted as quads, marks and pre-shaped lines.
pub use super::painted_row::{DropLine, Shown};
use super::row_text::{bold_name, prepare};
pub use super::row_text::{drawn_letters, drawn_name};
use super::{
    columns::{Column, Layout},
    pane::Held,
    ListState, Metrics, Palette, RowStates, CACHE_SCREENS, CUT_DIM,
};
use crate::palette::Theme;
use crate::row::{
    cache::{Extra, Shaping},
    marks::ClipMark,
};
use gpui::{
    point, px, relative, size, App, Bounds, Element, ElementId, GlobalElementId, GlyphRun, Hsla,
    InspectorElementId, IntoElement, LayoutId, Pixels, SharedString, Style, TransformationMatrix,
    Window,
};
use std::{cell::RefCell, rc::Rc};

mod paint;

pub use super::loading::loading_bar;

// The list surface's fixed row height: the scroll model and every reader share it from here.
pub const ROW_HEIGHT: f32 = 31.;

pub struct ListElement {
    held: Rc<Held>,
    scroll_y: f32,
    states: RowStates,
    state: Rc<RefCell<ListState>>,
    search_feedback: Option<crate::window::search::Draw>,
    shown: Option<Rc<[usize]>>,
}

impl ListElement {
    /// A pane with only its cursor, focused, as the window draws it until focus and selection register their states.
    pub fn new(
        held: Rc<Held>,
        scroll_y: f32,
        cursor: usize,
        state: Rc<RefCell<ListState>>,
    ) -> Self {
        let states = RowStates::cursor_only(held.listing, cursor);
        Self::with_states(held, scroll_y, states, state)
    }

    pub fn with_states(
        held: Rc<Held>,
        scroll_y: f32,
        states: RowStates,
        state: Rc<RefCell<ListState>>,
    ) -> Self {
        Self {
            held,
            scroll_y,
            states,
            state,
            search_feedback: None,
            shown: None,
        }
    }

    /// A filter's drawn rows, None for every row; a view position then draws the listing row at that place.
    pub(crate) fn with_filter(mut self, shown: Option<Rc<[usize]>>) -> Self {
        self.shown = shown;
        self
    }

    pub(crate) fn with_search_feedback(
        mut self,
        draw: Option<crate::window::search::Draw>,
    ) -> Self {
        self.search_feedback = draw;
        self
    }
}

/// What prepaint resolved for paint: the palette, the geometry and the drawn columns.
#[derive(Clone, Copy)]
pub struct Frame {
    palette: Palette,
    metrics: Metrics,
    layout: Layout,
    // The row's span left of the scroll lane, and the caption size the loading bar takes its height from.
    row_width: f32,
    caption: f32,
}

// Whole cells of this advance in a width, the unit Format.middleElide() budgets in.
fn cells(width: f32, advance: f32) -> usize {
    if advance > 0. {
        (width / advance).floor().max(0.) as usize
    } else {
        0
    }
}

/// Paints a prepared line from the tiles its glyph run kept, so a row already seen costs no lookup per glyph.
pub(super) fn paint_line(
    run: &GlyphRun,
    x: Pixels,
    top: Pixels,
    height: f32,
    color: Hsla,
    window: &mut Window,
) {
    let line = run.line();
    let baseline = top + (px(height) - line.ascent - line.descent) / 2. + line.ascent;
    let scale = window.scale_factor();
    let baseline = px((f32::from(baseline) * scale).floor() / scale);
    #[cfg(test)]
    crate::bfx_cols_tests::record_line(run, x, baseline);
    let _ = window.paint_glyph_run(point(x, baseline), run, color);
}

pub(super) fn paint_mark(
    key: SharedString,
    data: &'static [u8],
    at: gpui::Point<Pixels>,
    side: f32,
    ink: Hsla,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let bounds = Bounds::new(at, size(px(side), px(side)));
    #[cfg(test)]
    crate::bfx_cols_tests::record_mark(&key, bounds);
    window
        .paint_svg(
            bounds,
            key,
            Some(data),
            TransformationMatrix::unit(),
            ink,
            cx,
        )
        .is_ok()
}

impl IntoElement for ListElement {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for ListElement {
    type RequestLayoutState = ();
    type PrepaintState = Frame;

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            size: size(relative(1.).into(), relative(1.).into()),
            ..Style::default()
        };
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Frame {
        let mut state = self.state.borrow_mut();
        let (metrics, _, layout) = state.layout(f32::from(bounds.size.width), window);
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
        let height = f32::from(bounds.size.height);
        let drawn_total = self.shown.as_ref().map_or(held.total, |rows| rows.len());
        // A refused rename grows its row and moves the rows below it down by the band.
        let grow = self.states.grow;
        let (first, last) = grow.span(self.scroll_y, height, metrics.row, drawn_total);
        rows.begin(
            &shaping,
            ((height / metrics.row).ceil() as usize).max(1) * CACHE_SCREENS,
        );
        visible.clear();
        let revision = view.mark_revision(held.listing);
        let mut loading = 0;
        // A thumbnail is filtered to the mark slot's device pixels, the side super::picker::paint_icon draws it at.
        let side = if view.dual {
            metrics.mark
        } else {
            metrics.slot
        };
        let slot_pixels = (side * window.scale_factor()).ceil() as u32;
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
                });
                continue;
            };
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
            let (prepared, _extra, clip) =
                rows.get_or_prepare_marked(index, facts, revision, drop, resolve, |extra| {
                    let shaping = super::outline::shaping(&shaping, facts, &metrics, advance.body);
                    prepare(facts, extra, &shaping, view, &layout, blank, window)
                });
            let bold_match = marks.cursor && (view.searching || !marks.selected);
            if bold_match && prepared.run.is_some() {
                prepared
                    .bold
                    .get_or_init(|| bold_name(&prepared, &shaping, window));
            }
            visible.push(Shown {
                index,
                view: view_at,
                prepared: Some(prepared),
                clip,
                state: marks,
                bold_match,
                // Row.qml dims a cut row's thumbnail with the rest of its mark.
                picture: pictures.lend(index, facts).map(|picture| {
                    let dim = if clip == Some(ClipMark::Cut) {
                        CUT_DIM
                    } else {
                        1.
                    };
                    pictures.slotted(picture, slot_pixels, dim)
                }),
            });
        }
        *drawn = super::Drawn {
            bounds,
            mask: bounds,
            layout,
            metrics,
            palette: Some(palette.text_inks(window, cx)),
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
            palette,
            metrics,
            layout,
            row_width,
            caption,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        frame: &mut Frame,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.paint_rows(bounds, *frame, window, cx);
    }
}
