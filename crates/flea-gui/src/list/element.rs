//! The List Element: one custom Element for the whole pane, fixed-height rows painted as quads, marks and pre-shaped lines.
pub use super::painted_row::{DropLine, Shown};
pub use super::row_text::{drawn_letters, drawn_name};
use super::{columns::Layout, pane::Held, ListState, Metrics, Palette, RowStates};
use gpui::{
    point, px, size, App, Bounds, Element, ElementId, GlobalElementId, GlyphRun, Hsla,
    InspectorElementId, LayoutId, Pixels, SharedString, TransformationMatrix, Window,
};
use std::{cell::RefCell, rc::Rc};

mod accessibility;
mod cut_picture;
mod paint;
mod prepaint;

pub use super::loading::loading_bar;

// The list surface's fixed row height: the scroll model and every reader share it from here.
pub const ROW_HEIGHT: f32 = 31.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reveal {
    Contain(usize),
    Within {
        at: Option<usize>,
        first: usize,
        last: usize,
    },
    /// A tile row at the Grid's top or bottom edge, moved only as far as the cursor's whole row needs.
    Row {
        at: Option<usize>,
        row: usize,
        bottom: bool,
    },
    Clamp,
}

impl Reveal {
    /// The List offset this reveal settles on, from the offset the view had.
    pub(crate) fn list_scroll(self, scroll: f32, row: f32, height: f32, total: usize) -> f32 {
        let contain = |at: usize| {
            let top = at as f32 * row;
            if top < scroll {
                top
            } else if height > 0. && top + row > scroll + height {
                top + row - height
            } else {
                scroll
            }
        };
        let scroll = match self {
            Self::Contain(at) => contain(at),
            Self::Within { at, first, last } => {
                let mut min_scroll = first as f32 * row;
                if first > 0 && (min_scroll / row).floor() < first as f32 {
                    min_scroll = min_scroll.next_up();
                }
                let mut max_scroll = if height > 0. {
                    ((last + 1) as f32 * row - height).max(min_scroll)
                } else {
                    min_scroll
                };
                if height > 0.
                    && max_scroll > min_scroll
                    && ((max_scroll + height) / row).ceil() as usize > last + 1
                {
                    max_scroll = max_scroll.next_down().max(min_scroll);
                }
                at.map_or(min_scroll, |at| contain(at).clamp(min_scroll, max_scroll))
            }
            // Only the Grid places tile rows.
            Self::Row { .. } | Self::Clamp => scroll,
        };
        if height > 0. {
            scroll.clamp(0., (total as f32 * row - height).max(0.))
        } else {
            scroll
        }
    }
}

pub struct ListElement {
    held: Rc<Held>,
    scroll_y: f32,
    states: RowStates,
    state: Rc<RefCell<ListState>>,
    search_feedback: Option<crate::window::search::Draw>,
    shown: Option<Rc<[usize]>>,
    jump_matches: Option<Rc<[usize]>>,
    owner: Option<crate::accessibility::PaneOwner>,
    a11y_click: Option<crate::accessibility::listing::ClickRow>,
    accessible_path: Option<String>,
    icon_path: Option<Rc<str>>,
    covered: bool,
    reveal: Option<Reveal>,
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
            jump_matches: None,
            owner: None,
            a11y_click: None,
            accessible_path: None,
            icon_path: None,
            covered: false,
            reveal: None,
        }
    }

    pub(crate) fn covered(mut self, covered: bool) -> Self {
        self.covered = covered;
        self
    }

    pub(crate) fn with_icon_path(mut self, path: Rc<str>) -> Self {
        self.icon_path = Some(path);
        self
    }

    pub(crate) fn with_a11y_click(
        mut self,
        click: crate::accessibility::listing::ClickRow,
        path: Option<&str>,
    ) -> Self {
        self.a11y_click = Some(click);
        self.accessible_path = path.map(str::to_owned);
        self
    }

    pub(crate) fn with_accessibility(
        mut self,
        owner: crate::accessibility::PaneOwner,
        path: Option<&str>,
    ) -> Self {
        self.owner = Some(owner);
        self.accessible_path = path.map(str::to_owned);
        self
    }

    /// A filter's drawn rows, None for every row; a view position then draws the listing row at that place.
    pub(crate) fn with_filter(mut self, shown: Option<Rc<[usize]>>) -> Self {
        self.shown = shown;
        self
    }

    pub(crate) fn with_reveal(mut self, reveal: Option<Reveal>) -> Self {
        self.reveal = reveal;
        self
    }

    pub(crate) fn with_jump_matches(mut self, matches: Option<Rc<[usize]>>) -> Self {
        self.jump_matches = matches;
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

/// What prepaint resolved for paint: the palette, text inks, geometry and drawn columns.
pub struct Frame {
    cut_pictures: foldhash::HashMap<usize, gpui::AnyElement>,
    palette: Palette,
    text: Palette,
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
    crate::bfx_cols_tests::record_line(run, x, baseline, color);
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

impl Element for ListElement {
    type RequestLayoutState = ();
    type PrepaintState = (Frame, accessibility::Accessible);

    fn id(&self) -> Option<ElementId> {
        Some(
            (
                "file-list",
                self.owner.as_ref().map_or(0, |owner| owner.side),
            )
                .into(),
        )
    }

    fn a11y_role(&self) -> Option<gpui::Role> {
        Some(gpui::Role::List)
    }

    fn write_a11y_info(&self, node: &mut gpui::accesskit::Node) {
        node.set_multiselectable();
    }

    fn a11y_synthetic_children(
        &mut self,
        (_, accessible): &mut Self::PrepaintState,
        builder: &mut gpui::A11ySubtreeBuilder,
    ) {
        self.accessible_rows(accessible, builder);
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
        (crate::accessibility::fill_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> (Frame, accessibility::Accessible) {
        let mut accessible = accessibility::Accessible::new(bounds, window);
        let frame = self.prepaint_rows(bounds, &mut accessible, window, cx);
        (frame, accessible)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        (frame, accessible): &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.accessible_actions(accessible, window);
        if !self.covered {
            self.paint_rows(bounds, frame, window, cx);
        }
    }
}
