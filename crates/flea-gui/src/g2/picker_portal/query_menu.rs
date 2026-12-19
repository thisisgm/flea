//! The same text menu serves both chooser query strips.
use super::Picker;
use crate::g2::context_menus::menu::Outcome;
use crate::path::text_menu::{apply, Applied};
use gpui::{AnyElement, Context, KeyDownEvent, Pixels, Point, Window};

impl Picker {
    pub(super) fn open_query_menu(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.answered() || self.folder_busy() || self.accept_state().submitting() {
            return false;
        }
        let search = self.search.owner.entry.borrow();
        let entry = if self.search.owner.typing() {
            &*search
        } else if self.find.owner.typing() {
            &self.find.entry
        } else {
            return false;
        };
        if entry.marked.is_some() {
            return false;
        }
        window.focus(&self.focus, cx);
        self.query_menu
            .open(entry, &self.locale.catalog, at, window, cx);
        cx.notify();
        true
    }

    pub(super) fn query_menu_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.query_menu.opened() {
            return false;
        }
        let outcome = self.query_menu.key(event, window);
        self.query_menu_answer(outcome, window, cx);
        true
    }

    fn query_menu_answer(&mut self, outcome: Outcome, _: &mut Window, cx: &mut Context<Self>) {
        if let Outcome::Fire { action, .. } = &outcome {
            if self.search.owner.typing() {
                let generation = {
                    let mut entry = self.search.owner.entry.borrow_mut();
                    (apply(&mut entry, action, cx) == Applied::Edited).then_some(entry.generation)
                };
                if let Some(generation) = generation {
                    self.search_update(
                        None,
                        |search, host| search.commit_query(generation, host),
                        cx,
                    );
                } else {
                    self.refresh_search_strip(cx);
                }
            } else if self.find.owner.typing() {
                if apply(&mut self.find.entry, action, cx) == Applied::Edited {
                    self.find_changed(cx);
                } else {
                    self.find_refresh(cx);
                }
            }
        }
        self.query_menu.settle(&outcome);
        cx.notify();
    }

    pub(super) fn query_menu_overlay(&self, cx: &Context<Self>) -> Option<AnyElement> {
        self.query_menu.overlay(
            &cx.entity(),
            gpui::px(crate::compositor::corner(cx)),
            Self::query_menu_answer,
        )
    }
}
