//! Mouse selection over the existing shaped preview runs, without moving keyboard focus.
use gpui::{
    App, Bounds, ClipboardItem, Global, KeyDownEvent, LineLayout, MouseDownEvent, Pixels, Point,
    Window, WindowId,
};
pub(crate) mod input;
pub(crate) mod selectable_text;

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
pub use input::paint;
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
    word: Option<Range<Position>>,
    copied: Option<String>,
    copy_requested: bool,
    pending: bool,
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
}

impl Selection {
    pub fn clear(&mut self) {
        *self.state.borrow_mut() = State::default();
        self.chunks.clear();
        self.lines = None;
        self.gaps.clear();
    }

    /// Marks the range's text as still on its way, so Copy waits for it instead of taking what is drawn.
    pub fn set_pending(&self, pending: bool) {
        self.state.borrow_mut().pending = pending;
    }

    /// True while a range's text is on its way or a Copy is waiting for it.
    pub fn waiting(&self) -> bool {
        let s = self.state.borrow();
        s.pending || s.copy_requested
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
        let word = (event.click_count == 2).then(|| self.word_under(at, hit));
        self.press_at(event, hit, word, window, cx);
    }

    pub(super) fn press_at(
        &self,
        event: &MouseDownEvent,
        hit: Position,
        word: Option<Range<Position>>,
        window: &Window,
        cx: &mut App,
    ) {
        let mut s = self.state.borrow_mut();
        if let Some(word) = word {
            s.anchor = Some(word.start);
            s.head = word.end;
            s.word = Some(word);
        } else {
            if !event.modifiers.shift || s.anchor.is_none() {
                s.anchor = Some(hit);
            }
            s.head = hit;
            s.word = None;
        }
        s.dragging = true;
        s.copy_requested = false;
        s.copied = None;
        drop(s);
        self.publish(window, cx);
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
        let word = self.state.borrow().word.clone();
        let head = if let Some(word) = &word {
            if hit < word.start {
                self.word(hit).start
            } else {
                self.word(hit).end
            }
        } else {
            hit
        };
        let mut state = self.state.borrow_mut();
        if let Some(word) = word {
            state.anchor = Some(if hit < word.start {
                word.end
            } else {
                word.start
            });
        }
        if state.head != head {
            state.copy_requested = false;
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
        if self.state.borrow().pending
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
        let mut next = range.start.chunk;
        for (&id, chunk) in self.chunks.range(range.start.chunk..=range.end.chunk) {
            if self.contiguous && id != next {
                return None;
            }
            next = id + 1;
            chunk.append_selected(&mut out, chunk.raw_span(id, &range))?;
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
        if state.copy_requested && !state.pending && !state.dragging {
            state.copy_requested = false;
            if let Some(text) = &state.copied {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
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
                clear: None,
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

/// Handles text-selection keys while a preview owns the selection.
pub fn key(event: &KeyDownEvent, window: &mut Window, cx: &mut App) -> bool {
    let Some(active) = cx
        .try_global::<Active>()
        .and_then(|a| a.0.get(&window.window_handle().window_id()))
    else {
        return false;
    };
    let Some(state) = active.state.upgrade() else {
        return false;
    };
    if input::is_select_all(event) && state.borrow().anchor.is_some() {
        if let Some(select_all) = active.select_all.clone() {
            select_all(window, cx);
            cx.stop_propagation();
            return true;
        }
    }
    let mut state = state.borrow_mut();
    let mods = event.keystroke.modifiers;
    if event.keystroke.key == "escape" && !mods.modified() && state.anchor.is_some() {
        let selected = state.anchor.is_some_and(|anchor| anchor != state.head);
        drop(state);
        clear_window(window, cx);
        if selected {
            cx.stop_propagation();
            return true;
        }
        return false;
    }
    if event.keystroke.key.eq_ignore_ascii_case("c")
        && mods.control
        && !mods.alt
        && !mods.platform
        && !mods.shift
    {
        if let Some(text) = &state.copied {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            cx.stop_propagation();
            return true;
        }
        let selected = state.anchor.is_some_and(|anchor| anchor != state.head);
        if selected && (state.pending || state.dragging) {
            state.copy_requested = true;
            cx.stop_propagation();
            return true;
        }
    }
    false
}

#[cfg(test)]
#[path = "selection_tests.rs"]
pub(super) mod tests;
