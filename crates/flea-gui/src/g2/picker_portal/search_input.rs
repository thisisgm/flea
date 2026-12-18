//! IME / EntityInputHandler adapter for the file picker's search query strip.
use super::picker::Picker;
use crate::path::{
    entry::Entry,
    field::{ime_bounds, ime_index, Line},
};
use gpui::{
    App, Bounds, Context, EntityInputHandler, Pixels, Point, UTF16Selection, WeakEntity, Window,
};
use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::Rc,
};

pub struct SearchInput {
    pub(super) picker: WeakEntity<Picker>,
    pub(super) generation: u64,
    pub(super) entry: Rc<RefCell<Entry>>,
    pub(super) line: Rc<RefCell<Line>>,
    pub(super) bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl SearchInput {
    fn active(&self, window: &Window, cx: &App) -> bool {
        let Some(picker) = self.picker.upgrade() else {
            return false;
        };
        let picker = picker.read(cx);
        !picker.answered()
            && picker.focus.is_focused(window)
            && picker.search.typing()
            && self.entry.borrow().session() == Some(self.generation)
            && self.line.borrow().accepts(&self.entry.borrow())
    }

    fn commit(&mut self, cx: &mut Context<Self>) {
        let generation = self.entry.borrow().generation;
        if let Some(picker) = self.picker.upgrade() {
            picker.update(cx, |picker, cx| picker.search_commit_query(generation, cx));
        }
    }

    fn redraw(&self, cx: &mut Context<Self>) {
        if let Some(picker) = self.picker.upgrade() {
            picker.update(cx, |_, cx| cx.notify());
        }
    }
}

impl EntityInputHandler for SearchInput {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        self.active(window, cx)
            .then(|| self.entry.borrow().ime_text(&range, adjusted))
            .flatten()
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        self.active(window, cx)
            .then(|| self.entry.borrow().ime_selection())
    }

    fn marked_text_range(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.active(window, cx)
            .then(|| self.entry.borrow().ime_marked())
            .flatten()
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active(window, cx) && self.entry.borrow_mut().ime_unmark() {
            self.commit(cx);
        }
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active(window, cx) && self.entry.borrow_mut().ime_replace(range, text) {
            self.commit(cx);
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active(window, cx) && self.entry.borrow_mut().ime_mark(range, text, selected) {
            self.redraw(cx);
        }
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        if !self.active(window, cx) {
            return None;
        }
        let line = self.line.borrow();
        Some(ime_bounds(
            &line,
            &self.entry.borrow(),
            &range,
            self.bounds.get()?,
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        if !self.active(window, cx) {
            return None;
        }
        let line = self.line.borrow();
        Some(ime_index(
            &line,
            &self.entry.borrow(),
            point.x - self.bounds.get()?.left(),
        ))
    }
}
