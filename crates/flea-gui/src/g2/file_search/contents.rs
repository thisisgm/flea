//! Contents results: one fixed-height block per match, the file's row then its first matching line, painted from prepared runs.
use super::run::RUN_WASH;
#[path = "contents_palette.rs"]
mod palette;
pub use palette::Palette;
#[path = "contents_text.rs"]
mod text;
use crate::list::{RowStates, Typeface};
use crate::window::glass::producers::{self, Producer};
use crate::{palette::Selection, row};
use flea::protocol::RowFacts;
use gpui::{
    fill, point, px, relative, size, App, Bounds, ContentMask, Element, ElementId, GlobalElementId,
    GlyphRun, InspectorElementId, LayoutId, Pixels, Style, TransformationMatrix, Window,
};
use std::{cell::RefCell, collections::HashMap, rc::Rc};
pub(crate) use text::BlockLayout;
use text::{paint_at, prepare};
#[cfg(test)]
type PaintedLine = (usize, u64, String, Bounds<Pixels>, bool, bool, bool);

#[cfg(test)]
thread_local! {
    pub(crate) static PAINTED_LINES: RefCell<Option<Vec<PaintedLine>>> = const { RefCell::new(None) };
}
// boards_find.py: the result row 31, its matching line 20 at caption 12, 4 of air under the block.
pub const ROW_H: f32 = 31.;
pub const LINE_H: f32 = 20.;
pub const BLOCK_PAD: f32 = 4.;
pub const BLOCK_H: f32 = ROW_H + LINE_H + BLOCK_PAD;
const CURSOR_WASH: f32 = 0.18;
// ui.py .row.hover: the pointer's row is the foreground at 8%, and its mark lifts to the foreground.
const HOVER: f32 = 0.08;
const EDGE_W: f32 = 2.;
// The run's wash is its inline box, the board's 1.2 line height at caption size.
const RUN_LINE: f32 = 1.2;

/// One contents match as its producer will hand it over: the row's facts, the line's number and text.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub row: RowFacts,
    pub location: String,
    pub line_no: u64,
    pub line: String,
}

/// The held window of blocks, the integer-count model of every list.
#[derive(Clone, Debug, Default)]
pub struct Held {
    pub listing: usize,
    pub total: usize,
    pub start: usize,
    pub blocks: Vec<Block>,
}

impl Held {
    pub fn block(&self, index: usize) -> Option<&Block> {
        index
            .checked_sub(self.start)
            .and_then(|at| self.blocks.get(at))
    }
}

/// Visible blocks for a viewport: every block any pixel of the viewport crosses, and none past the count.
pub fn visible(scroll_y: f32, height: f32, total: usize) -> std::ops::Range<usize> {
    visible_at(scroll_y, height, total, BLOCK_H)
}

fn visible_at(scroll_y: f32, height: f32, total: usize, pitch: f32) -> std::ops::Range<usize> {
    let first = (scroll_y.max(0.) / pitch).floor() as usize;
    let last = (((scroll_y.max(0.) + height) / pitch).ceil() as usize).min(total);
    first.min(last)..last
}

pub struct Prepared {
    pub name: GlyphRun,
    pub location: GlyphRun,
    pub size: GlyphRun,
    pub number: GlyphRun,
    pub line: GlyphRun,
    pub line_x: Pixels,
    // The run's span on the line, absent inside the cursor's highlight where the run is bold instead.
    pub wash: Option<(Pixels, Pixels)>,
    pub mark: row::marks::Mark,
}

#[derive(PartialEq)]
struct Key {
    listing: usize,
    lifted: bool,
    width: Pixels,
    scale: u32,
    languages: bool,
}

pub struct ContentsState {
    languages: bool,
    pub typeface: Typeface,
    pub query: String,
    entries: HashMap<usize, (Key, Rc<Prepared>)>,
    // The query the held entries were shaped for; a new query drops them all.
    shaped_for: String,
    pub visible: Vec<(usize, Rc<Prepared>)>,
    pub misses: u64,
    // The localized words the size cell prints, the same ones the list reads.
    words: row::format::Words,
}

impl ContentsState {
    pub fn apply_settings(&mut self, data: &flea::jsondoc::Json) {
        self.languages =
            data.get("langMarks").and_then(flea::jsondoc::Json::as_bool) != Some(false);
    }

    pub fn new(typeface: Typeface, words: row::format::Words) -> Self {
        Self {
            languages: true,
            typeface,
            query: String::new(),
            entries: HashMap::new(),
            shaped_for: String::new(),
            visible: Vec::new(),
            misses: 0,
            words,
        }
    }
}

pub struct ContentsElement {
    held: Rc<Held>,
    scroll_y: f32,
    rows: RowStates,
    palette: Palette,
    state: Rc<RefCell<ContentsState>>,
    pub(crate) search_feedback: Option<crate::window::search::Draw>,
}

impl ContentsElement {
    pub fn new(
        held: Rc<Held>,
        scroll_y: f32,
        cursor: usize,
        palette: Palette,
        state: Rc<RefCell<ContentsState>>,
    ) -> Self {
        let rows = RowStates::cursor_only(held.listing, cursor);
        Self {
            held,
            scroll_y,
            rows,
            palette,
            state,
            search_feedback: None,
        }
    }

    /// The same listing-scoped selection, focus and pointer snapshot as the underlying list.
    pub fn with_states(mut self, rows: RowStates) -> Self {
        self.rows = rows;
        self
    }

    /// The block under the pointer, which the window's hover tracking names at the join.
    pub fn hovered(mut self, index: Option<usize>) -> Self {
        self.rows.hovered = index;
        self
    }
}

impl Element for ContentsElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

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
        _: &mut App,
    ) {
        let mut state = self.state.borrow_mut();
        let layout = BlockLayout::new(&state.typeface);
        let width = bounds.size.width;
        let range = visible_at(
            self.scroll_y,
            f32::from(bounds.size.height),
            self.held.total,
            layout.pitch,
        );
        // The bound follows the viewport: entries outside three screens of it go.
        let keep = range.start.saturating_sub(range.len() * 2)..range.end + range.len() * 2;
        state.entries.retain(|index, _| keep.contains(index));
        if state.shaped_for != state.query {
            state.entries.clear();
            let query = state.query.clone();
            state.shaped_for = query;
        }
        state.visible.clear();
        for index in range {
            let Some(block) = self.held.block(index) else {
                continue;
            };
            let key = Key {
                listing: self.held.listing,
                lifted: self.rows.row(index, self.held.listing).cursor,
                width,
                scale: window.scale_factor().to_bits(),
                languages: state.languages,
            };
            let hit = state
                .entries
                .get(&index)
                .filter(|(held, _)| *held == key)
                .map(|(_, prepared)| Rc::clone(prepared));
            let prepared = match hit {
                Some(prepared) => prepared,
                None => {
                    state.misses += 1;
                    let prepared =
                        Rc::new(prepare(block, &state, key.lifted, width, &layout, window));
                    state.entries.insert(index, (key, Rc::clone(&prepared)));
                    prepared
                }
            };
            state.visible.push((index, prepared));
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let state = self.state.borrow();
        let palette = self.palette;
        let layout = BlockLayout::new(&state.typeface);
        let (band, line) = (layout.band, layout.line);
        let selection = palette
            .selected(RUN_WASH)
            .for_window(palette.background, window, cx);
        let (left, right) = (bounds.origin.x, bounds.origin.x + bounds.size.width);
        let plane = producers::color(Producer::Listing, palette.background, window, cx);
        let marks = producers::row_marks(palette.background, palette.foreground, window, cx);
        let [foreground, metadata, muted] = [palette.foreground, palette.metadata, palette.muted]
            .map(|ink| producers::text_ink(ink, window, cx));
        let hidden = producers::listing_hidden_name(palette.muted, palette.background, window, cx);
        producers::paint(Producer::Listing, bounds, palette.background, window, cx);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for (index, prepared) in &state.visible {
                let row = self.rows.row(*index, self.held.listing);
                let lifted = row.lifted();
                let top = bounds.origin.y + px(*index as f32 * layout.pitch - self.scroll_y);
                let wash = if row.selected {
                    Some(selection.fill)
                } else if row.drop_target || (row.cursor && self.rows.focused) {
                    Some(palette.accent.opacity(CURSOR_WASH))
                } else if row.cursor {
                    Some(palette.foreground.opacity(crate::list::GREY_CURSOR))
                } else if row.hover_lit {
                    Some(palette.foreground.opacity(HOVER))
                } else {
                    None
                };
                if let Some(wash) = wash {
                    let block =
                        Bounds::new(point(left, top), size(bounds.size.width, px(layout.pitch)));
                    let focused = row.drop_target || (row.cursor && self.rows.focused);
                    let stroke = focused.then(|| {
                        let edge =
                            Bounds::new(point(left, top), size(px(EDGE_W), px(layout.pitch)));
                        (edge, palette.edge())
                    });
                    Selection::paint_row(plane, block, wash, stroke, window);
                }
                let ink = if row.selected {
                    selection.ink
                } else {
                    foreground
                };
                let name_ink = palette.name_ink(
                    self.held.block(*index).map(|block| &block.row),
                    lifted,
                    ink,
                    hidden,
                );
                let meta = if lifted { ink } else { metadata };
                let gutter = if lifted { ink } else { muted };
                let (key, data) = prepared.mark.svg();
                let mark_ink = if row.selected {
                    selection.icon
                } else if lifted {
                    marks.map_or(ink, |marks| marks.active)
                } else {
                    marks.map_or(palette.metadata_frame, |marks| marks.metadata_frame)
                };
                let mark_box = layout.mark(left, top);
                #[cfg(test)]
                crate::bfx_cols_tests::record_mark(&key, mark_box);
                let _ = window.paint_svg(
                    mark_box,
                    key,
                    Some(data),
                    TransformationMatrix::unit(),
                    mark_ink,
                    cx,
                );
                #[cfg(test)]
                super::contents_tests::glass::record_name_ink(name_ink);
                let name_x = left + layout.label;
                paint_at(&prepared.name, name_x, top, band, name_ink, window);
                let location_x = name_x + prepared.name.line().width;
                paint_at(&prepared.location, location_x, top, band, meta, window);
                let size_right = right - layout.end;
                paint_at(
                    &prepared.size,
                    size_right - prepared.size.line().width,
                    top,
                    band,
                    meta,
                    window,
                );
                let line_top = top + px(band);
                let line_x = left + prepared.line_x;
                let number_right = line_x - layout.gap;
                let _number_painted = paint_at(
                    &prepared.number,
                    number_right - prepared.number.line().width,
                    line_top,
                    line,
                    gutter,
                    window,
                );
                if let Some((start, end)) = prepared.wash {
                    let tall = f32::from(state.typeface.caption) * RUN_LINE;
                    let wash = Bounds::new(
                        point(line_x + start, line_top + px((line - tall) / 2.)),
                        size(end - start, px(tall)),
                    );
                    let highlight = if row.selected {
                        selection.matched
                    } else {
                        palette.accent.opacity(RUN_WASH)
                    };
                    window.paint_quad(fill(wash, highlight));
                }
                let _line_painted = paint_at(&prepared.line, line_x, line_top, line, ink, window);
                #[cfg(test)]
                if let Some(block) = self.held.block(*index) {
                    PAINTED_LINES.with(|lines| {
                        let mut lines = lines.borrow_mut();
                        let Some(lines) = lines.as_mut() else { return };
                        lines.push((
                            *index,
                            block.line_no,
                            block.line.clone(),
                            Bounds::new(point(left, line_top), size(bounds.size.width, px(line))),
                            _number_painted,
                            _line_painted,
                            row.selected,
                        ))
                    });
                }
            }
        });
        let Some(draw) = &self.search_feedback else {
            return;
        };
        if !state.visible.is_empty() {
            draw.painted(cx);
        }
    }
}
