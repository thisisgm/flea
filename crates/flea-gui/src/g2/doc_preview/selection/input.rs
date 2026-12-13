use super::{Active, Chunk, CopyState, Position, SelectAll, Selection, Span};
use gpui::{
    div, fill, point, px, size, App, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, Div,
    GlyphRun, Hsla, InteractiveElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    Pixels, Point, Styled, Window,
};
use std::{ops::Range, rc::Rc, sync::Arc};

pub(crate) fn is_select_all(event: &KeyDownEvent) -> bool {
    let mods = event.keystroke.modifiers;
    event.keystroke.key.eq_ignore_ascii_case("a")
        && mods.control
        && !mods.alt
        && !mods.platform
        && !mods.shift
}

impl Selection {
    pub(crate) fn arm<V: 'static>(
        &self,
        window: &Window,
        cx: &mut Context<V>,
        select: fn(&mut V, &mut Window, &mut Context<V>),
    ) {
        let view = cx.weak_entity();
        self.set_action(
            window,
            cx,
            Rc::new(move |window, cx| {
                let _ = view.update(cx, |view, cx| select(view, window, cx));
            }),
        );
    }

    pub(in crate::g2::doc_preview) fn arm_actions<V: 'static>(
        &self,
        window: &Window,
        cx: &mut Context<V>,
        clear: fn(&mut V, &mut Context<V>),
        repeat: fn(&mut V, &mut Context<V>),
    ) {
        let view = cx.weak_entity();
        let blocked_view = view.clone();
        if let Some(active) = cx
            .global_mut::<Active>()
            .0
            .get_mut(&window.window_handle().window_id())
        {
            active.clear = Some(Rc::new(move |cx| {
                let _ = view.update(cx, clear);
            }));
            active.repeat_blocked = Some(Rc::new(move |cx| {
                let _ = blocked_view.update(cx, repeat);
            }));
        }
    }

    pub(super) fn set_action(&self, window: &Window, cx: &mut App, select: SelectAll) {
        self.publish(window, cx);
        if let Some(active) = cx
            .global_mut::<Active>()
            .0
            .get_mut(&window.window_handle().window_id())
        {
            active.select_all = Some(select);
        }
    }

    pub(crate) fn all(&self, end: Position, window: &Window, cx: &mut App) {
        let mut state = self.state.borrow_mut();
        state.anchor = Some(Position::default());
        state.head = end;
        state.dragging = false;
        state.word = None;
        if state.copy_state == CopyState::Gesture {
            state.copy_state = CopyState::Idle;
        }
        state.copy_requested = false;
        state.copied = None;
        drop(state);
        self.publish(window, cx);
    }

    pub(crate) fn extend_all(&self, end: Position) {
        let mut state = self.state.borrow_mut();
        state.head = end;
        state.copied = None;
        state.copy_state = CopyState::Pending;
    }

    pub(crate) fn all_chunks(&self, window: &Window, cx: &mut App) {
        if let Some((&chunk, _)) = self.chunks.last_key_value() {
            self.all(
                Position {
                    chunk,
                    byte: usize::MAX,
                },
                window,
                cx,
            );
            self.complete_copy(cx);
        }
    }

    pub(crate) fn chunk_text(&mut self, id: usize, text: String) {
        self.chunks.insert(id, Chunk::new(text));
    }

    pub(crate) fn span(
        &mut self,
        id: usize,
        start: usize,
        run: &GlyphRun,
        bounds: Bounds<Pixels>,
        clip: Bounds<Pixels>,
    ) {
        self.spans.push(Span {
            chunk: id,
            start,
            len: run.line().len,
            bounds,
            line: Arc::clone(run.line()),
            clip: bounds.intersect(&clip),
            reach: bounds.right(),
            end_byte: None,
        });
    }
}

pub(crate) fn selectable<V: 'static>(
    cx: &mut Context<V>,
    selection: impl Fn(&mut V) -> &mut Selection + Copy + 'static,
    select_all: fn(&mut V, &mut Window, &mut Context<V>),
) -> Div {
    let release = cx.listener(move |view, _, _, cx| selection(view).release(cx));
    div()
        .cursor(CursorStyle::IBeam)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |view, event: &MouseDownEvent, window, cx| {
                let state = selection(view);
                state.press(event, event.position, window, cx);
                state.arm(window, cx, select_all);
                cx.stop_propagation();
                cx.notify();
            }),
        )
        .on_mouse_move(
            cx.listener(move |view, event: &MouseMoveEvent, window, cx| {
                let state = selection(view);
                if state.dragging() && event.pressed_button == Some(MouseButton::Left) {
                    state.motion(event.position, window, cx);
                    cx.notify();
                }
            }),
        )
        .on_mouse_up(MouseButton::Left, release)
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(move |view, _, _, cx| selection(view).release(cx)),
        )
        .on_mouse_down_out(cx.listener(move |view, event: &MouseDownEvent, _, cx| {
            let state = selection(view);
            if event.button == MouseButton::Left && state.engaged() {
                state.clear_range();
                cx.notify();
            }
        }))
}

impl Selection {
    pub(crate) fn engaged(&self) -> bool {
        self.state.borrow().anchor.is_some()
    }

    /// Marks the range's text as still on its way, so Copy waits for it instead of taking what is drawn.
    pub fn set_pending(&self, pending: bool) {
        self.state.borrow_mut().copy_state = if pending {
            CopyState::Pending
        } else {
            CopyState::Idle
        };
    }

    /// True while a range's text is on its way or a Copy is waiting for it.
    pub fn waiting(&self) -> bool {
        let s = self.state.borrow();
        matches!(s.copy_state, CopyState::Pending | CopyState::Gesture) || s.copy_requested
    }

    pub(in crate::g2::doc_preview) fn block_copy(&self) {
        let mut state = self.state.borrow_mut();
        state.copy_state = CopyState::Blocked;
        state.copy_requested = false;
        state.copied = None;
        state.dragging = false;
    }

    pub(in crate::g2::doc_preview) fn unblock_copy(&self) {
        let mut state = self.state.borrow_mut();
        if state.copy_state == CopyState::Blocked {
            state.copy_state = CopyState::Idle;
        }
    }

    pub(crate) fn clear_range(&self) {
        *self.state.borrow_mut() = Default::default();
    }

    pub(crate) fn draw(
        &self,
        index: usize,
        run: &GlyphRun,
        origin: Point<Pixels>,
        color: Hsla,
        window: &mut Window,
        cx: &App,
    ) {
        let _ = window.paint_glyph_run(origin, run, color);
        if let Some(span) = self.spans.get(index) {
            self.draw_span(span, run, origin, color, window, cx);
        }
    }

    pub(crate) fn draw_span(
        &self,
        span: &Span,
        run: &GlyphRun,
        origin: Point<Pixels>,
        color: Hsla,
        window: &mut Window,
        cx: &App,
    ) {
        if let Some(part) = self.part(span.chunk, span.start, span.len) {
            let theme = cx
                .try_global::<crate::palette::Theme>()
                .copied()
                .unwrap_or_default();
            window.paint_layer(span.clip, |window| {
                paint(
                    run,
                    origin,
                    span.bounds,
                    part,
                    None,
                    (theme.accent, selected_ink(color, &theme)),
                    window,
                );
            });
        }
    }
}

// Matches the rename and path field selection wash.
pub(crate) const SELECTION: f32 = 0.24;
// A deeper accent wash stays visible on bright PDF paper and keeps dark glyphs legible.
pub(crate) const PDF_SELECTION: f32 = 0.36;

// Midpoint that determines whether selected ink needs to lighten or darken.
const DARK_SURFACE_CUTOFF: f32 = 0.5;
// Move each ink toward higher contrast while preserving differences within the clamp.
const SELECTED_LIGHTNESS_SHIFT: f32 = 0.10;
// Keep dark-surface ink legible and leave room for brighter roles.
const DARK_SELECTED_MIN_L: f32 = 0.86;
const DARK_SELECTED_MAX_L: f32 = 0.95;
// Keep light-surface ink dark enough to read and leave room for darker roles.
const LIGHT_SELECTED_MIN_L: f32 = 0.08;
const LIGHT_SELECTED_MAX_L: f32 = 0.22;

pub(crate) fn selected_ink(ink: Hsla, theme: &crate::palette::Theme) -> Hsla {
    let l = if theme.surface.l < DARK_SURFACE_CUTOFF {
        (ink.l + SELECTED_LIGHTNESS_SHIFT).clamp(DARK_SELECTED_MIN_L, DARK_SELECTED_MAX_L)
    } else {
        (ink.l - SELECTED_LIGHTNESS_SHIFT).clamp(LIGHT_SELECTED_MIN_L, LIGHT_SELECTED_MAX_L)
    };
    Hsla { l, ..ink }
}

/// Paint the field selection recipe over the original run, keeping its shaping and clip.
pub fn paint(
    run: &gpui::GlyphRun,
    origin: Point<Pixels>,
    band: Bounds<Pixels>,
    selected: Range<usize>,
    reach: Option<Pixels>,
    (accent, foreground): (Hsla, Hsla),
    window: &mut Window,
) {
    let line = run.line();
    let from = origin.x + line.x_for_index(selected.start);
    let to = (origin.x + line.x_for_index(selected.end)).max(reach.unwrap_or(px(0.)));
    let bounds = Bounds::new(point(from, band.top()), size(to - from, band.size.height));
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        window.paint_quad(fill(bounds, accent.opacity(SELECTION)));
        let _ = window.paint_glyph_run(origin, run, foreground);
        #[cfg(test)]
        super::ink_tests::record_painted_ink(foreground);
    });
}

pub(crate) fn select_office_text(
    view: &gpui::Entity<crate::g2::doc_preview::office::OfficeView>,
    window: &mut Window,
    cx: &mut App,
) {
    let office = view.read(cx);
    if office.office.wants_sheets() {
        let table = office.table.clone();
        table.update(cx, |view, cx| view.select_all_text(window, cx));
    } else {
        let pdf = office.pdf.clone();
        pdf.update(cx, |view, cx| view.select_all_text(window, cx));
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
    if is_select_all(event) && state.borrow().anchor.is_some() {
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
        super::clear_window(window, cx);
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
        if state.copy_state == CopyState::Gesture
            || (selected && (state.copy_state != CopyState::Idle || state.dragging))
        {
            if state.copy_state == CopyState::Blocked {
                let repeat = active.repeat_blocked.clone();
                drop(state);
                if let Some(repeat) = repeat {
                    repeat(cx);
                }
            } else {
                state.copy_requested = true;
            }
            cx.stop_propagation();
            return true;
        }
    }
    false
}
