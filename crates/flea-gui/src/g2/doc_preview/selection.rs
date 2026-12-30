//! Mouse selection over the existing shaped preview runs, without moving keyboard focus.
use gpui::{
    App, Bounds, ClipboardItem, Global, LineLayout, MouseDownEvent, Pixels, Point, Window, WindowId,
};
mod ink;
pub(crate) mod input;
pub(crate) mod selectable_text;

#[cfg(test)]
pub(super) mod ink_tests;

use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
    ops::Range,
    rc::{Rc, Weak},
    sync::Arc,
};

#[path = "selection_hit.rs"]
mod hit;

#[path = "selection_text.rs"]
mod text;
pub use input::{key, paint};
pub(super) use text::chunk_matches_cells;
pub use text::{Chunk, Lines};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Position {
    pub chunk: usize,
    pub byte: usize,
}

/// The last byte of a selected chunk is resolved when its source arrives.
pub(crate) const TO_END: usize = usize::MAX;

#[derive(Default)]
struct State {
    anchor: Option<Position>,
    head: Position,
    dragging: bool,
    unit: Option<(Unit, Range<Position>)>,
    copied: Option<String>,
    copy_requested: bool,
    copy_state: CopyState,
}

#[derive(Clone, Copy)]
pub(super) enum Unit {
    Word,
    Line,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum CopyState {
    #[default]
    Idle,
    Pending,
    Gesture,
    Blocked,
}

#[derive(Default)]
struct Active(HashMap<WindowId, ActiveSelection>);

type SelectAll = Rc<dyn Fn(&mut Window, &mut App)>;
type Clear = Rc<dyn Fn(&mut App)>;

#[derive(Default)]
struct ActiveSelection {
    state: Weak<RefCell<State>>,
    select_all: Option<SelectAll>,
    clear: Option<Clear>,
    repeat_blocked: Option<Clear>,
}
impl Global for Active {}

/// One drawn piece. Only the visible glyph layouts are retained for hit testing.
pub struct Span {
    pub chunk: usize,
    pub start: usize,
    pub len: usize,
    pub bounds: Bounds<Pixels>,
    pub line: Arc<LineLayout>,
    pub clip: Bounds<Pixels>,
    /// Where the next piece of the same line starts, so a range running on washes the gap between them.
    pub reach: Pixels,
    /// An elided run maps its line end to the full source length.
    pub end_byte: Option<usize>,
    /// Source offsets on either side of the inserted ellipsis.
    pub middle_elision: Option<(usize, usize)>,
}

#[derive(Default)]
pub struct Selection {
    state: Rc<RefCell<State>>,
    pub spans: Vec<Span>,
    pub clip: Bounds<Pixels>,
    pub chunks: BTreeMap<usize, Chunk>,
    pub lines: Option<Lines>,
    pub contiguous: bool,
    pub gaps: Vec<Range<usize>>,
    filename_bytes: Option<Rc<selectable_text::FilenameBytes>>,
}

impl Selection {
    pub fn clear(&mut self) {
        *self.state.borrow_mut() = State::default();
        self.chunks.clear();
        self.lines = None;
        self.gaps.clear();
        self.filename_bytes = None;
    }

    fn chunk(&self, id: usize) -> Option<std::borrow::Cow<'_, Chunk>> {
        match &self.lines {
            Some(lines) => Some(std::borrow::Cow::Owned(Chunk::new(
                lines.raw(id)?.to_owned(),
            ))),
            None => self.chunks.get(&id).map(std::borrow::Cow::Borrowed),
        }
    }

    pub fn range(&self) -> Option<Range<Position>> {
        let s = self.state.borrow();
        let anchor = s.anchor?;
        (anchor != s.head).then(|| anchor.min(s.head)..anchor.max(s.head))
    }

    pub fn dragging(&self) -> bool {
        self.state.borrow().dragging
    }

    pub fn press(
        &mut self,
        event: &MouseDownEvent,
        at: Point<Pixels>,
        window: &Window,
        cx: &mut App,
    ) {
        let Some(hit) = self.hit(at) else {
            self.clear();
            return;
        };
        let unit = self.click_unit(event.click_count, hit, || self.word_under(at, hit));
        self.press_at(event, hit, unit, window, cx);
    }

    pub(super) fn press_at(
        &self,
        event: &MouseDownEvent,
        hit: Position,
        unit: Option<(Unit, Range<Position>)>,
        window: &Window,
        cx: &mut App,
    ) {
        let mut s = self.state.borrow_mut();
        if let Some((_, range)) = &unit {
            s.anchor = Some(range.start);
            s.head = range.end;
        } else {
            if !event.modifiers.shift || s.anchor.is_none() {
                s.anchor = Some(hit);
            }
            s.head = hit;
        }
        s.unit = unit;
        s.dragging = true;
        if s.copy_state != CopyState::Gesture {
            s.copy_requested = false;
        }
        s.copied = None;
        drop(s);
        self.publish(window, cx);
    }

    pub(super) fn begin_copy_gesture(&self) {
        let mut state = self.state.borrow_mut();
        state.dragging = false;
        state.copy_state = CopyState::Gesture;
        state.copy_requested = false;
        state.copied = None;
    }

    pub(super) fn cancel_copy_gesture(&self) {
        let mut state = self.state.borrow_mut();
        state.copy_state = CopyState::Idle;
        state.copy_requested = false;
    }

    pub fn motion(&mut self, at: Point<Pixels>, window: &Window, cx: &mut App) {
        if !self.dragging() {
            return;
        }
        if let Some(hit) = self.hit(at) {
            self.motion_at(hit, window, cx);
        }
    }

    pub(super) fn motion_at(&self, hit: Position, window: &Window, cx: &mut App) {
        let unit = self.state.borrow().unit.clone();
        let (anchor, head) = if let Some((unit, anchor)) = unit {
            let range = match unit {
                Unit::Word => self.word(hit),
                Unit::Line => self.line(hit),
            };
            if hit < anchor.start {
                (Some(anchor.end), range.start)
            } else {
                (Some(anchor.start), range.end)
            }
        } else {
            (None, hit)
        };
        let mut state = self.state.borrow_mut();
        state.anchor = anchor.or(state.anchor);
        if state.head != head {
            if state.copy_state != CopyState::Gesture {
                state.copy_requested = false;
            }
            state.copied = None;
        }
        state.head = head;
        drop(state);
        self.publish(window, cx);
    }

    /// Ends a drag and takes the range's text once, for a Copy now or one asked during the drag.
    pub fn release(&mut self, cx: &mut App) {
        let dragged = std::mem::take(&mut self.state.borrow_mut().dragging);
        if dragged {
            self.complete_copy(cx);
        }
    }

    pub fn text(&self) -> Option<String> {
        let range = self.range()?;
        if self.state.borrow().copy_state != CopyState::Idle
            || self
                .gaps
                .iter()
                .any(|gap| range.start.chunk < gap.end && gap.start <= range.end.chunk)
        {
            return None;
        }
        let mut out = String::new();
        if let Some(lines) = &self.lines {
            for line in range.start.chunk..=range.end.chunk {
                if line != range.start.chunk && line != range.end.chunk {
                    out.push_str(lines.raw(line)?);
                    continue;
                }
                let chunk = Chunk::new(lines.raw(line)?.to_owned());
                out.push_str(chunk.raw.get(chunk.raw_span(line, &range))?);
            }
            return (!out.is_empty()).then_some(out);
        }
        let across_rows = range.start.chunk != range.end.chunk;
        let mut next = range.start.chunk;
        for (&id, chunk) in self.chunks.range(range.start.chunk..=range.end.chunk) {
            if self.contiguous && id != next {
                return None;
            }
            next = id + 1;
            chunk.append_selected(&mut out, chunk.raw_span(id, &range), across_rows)?;
        }
        if self.contiguous && next != range.end.chunk + 1 {
            return None;
        }
        (!out.is_empty()).then_some(out)
    }

    /// Takes the range's text; a waiting Copy is written once it settles, or dropped when no text came.
    pub fn complete_copy(&self, cx: &mut App) {
        let copied = self.text();
        let mut state = self.state.borrow_mut();
        state.copied = copied;
        if state.copy_requested && state.copy_state == CopyState::Idle && !state.dragging {
            state.copy_requested = false;
            if let Some(text) = &state.copied {
                cx.write_clipboard(
                    gpui::ClipboardKind::Standard,
                    ClipboardItem::new_string(text.clone()),
                );
            }
        }
    }

    fn publish(&self, window: &Window, cx: &mut App) {
        if cx.try_global::<Active>().is_none() {
            cx.set_global(Active::default());
        }
        let slot = cx
            .global_mut::<Active>()
            .0
            .entry(window.window_handle().window_id());
        let active = slot.or_default();
        if active.state.ptr_eq(&Rc::downgrade(&self.state)) {
            return;
        }
        if let Some(previous) = active.state.upgrade() {
            *previous.borrow_mut() = State::default();
        }
        let previous = std::mem::replace(
            active,
            ActiveSelection {
                state: Rc::downgrade(&self.state),
                select_all: None,
                ..ActiveSelection::default()
            },
        );
        if let Some(clear) = previous.clear {
            clear(cx);
        }
    }

    /// Where a piece's wash ends when the range runs on past it: the start of the line's next piece.
    pub fn wash_end(&self, span: &Span, part: Range<usize>) -> Option<Pixels> {
        let range = self.range()?;
        let end = Position {
            chunk: span.chunk,
            byte: span.start + span.len,
        };
        (part.end == span.len && range.end > end && span.reach > span.bounds.right())
            .then_some(span.reach)
    }

    /// The selected part of a shaped piece, in its byte offsets.
    pub fn part(&self, chunk: usize, start: usize, len: usize) -> Option<Range<usize>> {
        let range = self.range()?;
        if chunk < range.start.chunk || chunk > range.end.chunk {
            return None;
        }
        let from = if chunk == range.start.chunk {
            range.start.byte
        } else {
            0
        };
        let to = if chunk == range.end.chunk {
            range.end.byte
        } else {
            usize::MAX
        };
        let end = start + len;
        let (from, to) = (from.max(start), to.min(end));
        (from < to).then(|| from - start..to - start)
    }
}

/// A window losing the front clears its range and drops any waiting Copy.
pub fn blur(window: &mut Window, cx: &mut App) {
    reset_window(window, cx);
}

fn reset_window(window: &Window, cx: &mut App) -> bool {
    let id = window.window_handle().window_id();
    let Some(active) = cx.try_global::<Active>().and_then(|map| map.0.get(&id)) else {
        return false;
    };
    let clear = active.clear.clone();
    let engaged = active
        .state
        .upgrade()
        .is_some_and(|state| std::mem::take(&mut *state.borrow_mut()).anchor.is_some());
    if let Some(clear) = clear {
        clear(cx);
    }
    engaged
}

pub fn clear_window(window: &mut Window, cx: &mut App) {
    if reset_window(window, cx) {
        window.refresh();
    }
}

#[cfg(test)]
#[path = "selection_tests.rs"]
pub(super) mod tests;
