//! Preview Copy and Escape keep the listing's focus; without a range every key keeps its table's meaning.
use crate::{
    g2::{doc_preview::selection, status_feedback::line::MessageLine},
    state::Shell,
};
use flea::keys::Context as Keys;
use gpui::{App, Context, KeyDownEvent, MouseButton, MouseDownEvent, WeakEntity, Window};
use std::{cell::RefCell, rc::Rc};

struct OwnedNote {
    line: WeakEntity<MessageLine>,
    serial: u64,
    text: String,
}

#[derive(Default)]
pub(crate) struct PreviewFooter {
    shell: Option<WeakEntity<Shell>>,
    owned: Rc<RefCell<Option<OwnedNote>>>,
}

impl PreviewFooter {
    pub(crate) fn mount(&mut self, window: &Window, cx: &App) {
        self.shell = window
            .root::<super::root::Root>()
            .flatten()
            .map(|root| root.read(cx).shell.downgrade())
            .or_else(|| {
                window
                    .root::<Shell>()
                    .flatten()
                    .map(|shell| shell.downgrade())
            });
    }

    pub(crate) fn say(
        &self,
        message: impl FnOnce(&flea::i18n::I18n) -> String + 'static,
        cx: &mut App,
    ) {
        if let Some(shell) = self.shell.clone() {
            cx.defer(move |cx| {
                let _ = shell.update(cx, |shell, cx| {
                    let text = message(&shell.locale.catalog);
                    shell.status_note(&text, cx);
                });
            });
        }
    }

    pub(crate) fn say_owned(
        &self,
        message: impl FnOnce(&flea::i18n::I18n) -> String + 'static,
        cx: &mut App,
    ) {
        if let Some(shell) = self.shell.clone() {
            let owned = Rc::clone(&self.owned);
            cx.defer(move |cx| {
                let _ = shell.update(cx, |shell, cx| {
                    let text = message(&shell.locale.catalog);
                    let (line, serial) = shell.status_owned_note(&text, cx);
                    owned.replace(Some(OwnedNote { line, serial, text }));
                });
            });
        }
    }

    pub(crate) fn clear_owned(&self, cx: &mut App) {
        let owned = Rc::clone(&self.owned);
        cx.defer(move |cx| {
            if let Some(note) = owned.take() {
                let _ = note.line.update(cx, |line, cx| {
                    if line.drawn().primary.as_ref() == note.text.as_str() {
                        line.update(cx, |messages, now| messages.withdraw(note.serial, now));
                    }
                });
            }
        });
    }
}

impl Shell {
    pub(crate) fn key_with_preview(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.column_keys_follow_focus(window, cx);
        let eligible = !self.card_holds_keyboard(cx)
            && !self.menu_opened()
            && self.rename.edit.is_none()
            && !self.path_holds_keyboard(window, cx);
        if eligible
            && (selection::key(event, window, cx) || self.focused_preview_key(event, window, cx))
        {
            return;
        }
        if !eligible {
            selection::clear_window(window, cx);
        }
        let look = self.quick_look_open(cx);
        self.key(event, window, cx);
        if look != self.quick_look_open(cx) {
            selection::clear_window(window, cx);
        }
    }

    fn focused_preview_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let select_all = selection::input::is_select_all(event);
        if self.quick_look_open(cx) {
            if select_all {
                if let Some(host) = &self.quick_look {
                    let doc = host
                        .view
                        .read(cx)
                        .subject()
                        .and_then(|subject| subject.body.doc())
                        .cloned();
                    if let Some(doc) = doc {
                        doc.select_all_text(window, cx);
                        cx.stop_propagation();
                        return true;
                    }
                }
            }
            return false;
        }
        let Some(preview) = self
            .selection_preview(self.focus_side)
            .filter(|preview| preview.read(cx).focus.is_focused(window))
        else {
            return false;
        };
        let redraw = preview.update(cx, |preview, cx| {
            if select_all {
                preview.select_all_text(window, cx);
                true
            } else if event.keystroke.key == "r" && !event.keystroke.modifiers.modified() {
                let changed = preview.toggle_document_source(cx);
                if changed {
                    selection::clear_window(window, cx);
                }
                changed
            } else {
                false
            }
        });
        if redraw {
            cx.stop_propagation();
        }
        redraw
    }

    /// GPUI moves focus on an outside press without changing the key table; route the next key to the listing.
    fn column_keys_follow_focus(&mut self, window: &Window, cx: &mut Context<Self>) {
        let column = matches!(
            self.keyboard.context,
            Keys::Preview | Keys::Pdf | Keys::Media
        );
        if !column || self.quick_look_open(cx) {
            return;
        }
        let focused = (0..2)
            .filter_map(|side| self.selection_preview(side))
            .any(|preview| preview.read(cx).focus.is_focused(window));
        if !focused {
            self.keyboard.context = Keys::Listing;
        }
    }

    /// A middle press may close a tab; a left press on a column preview takes the keyboard back from the path bar.
    pub(crate) fn capture_press(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.middle_tab_pointer(event, window, cx);
        if event.button != MouseButton::Left
            || self.jobs_card_at(event.position, cx)
            || !self.path_holds_keyboard(window, cx)
        {
            return;
        }
        let on_preview = (0..2)
            .filter_map(|side| self.selection_preview(side))
            .any(|preview| {
                let preview = preview.read(cx);
                preview.visible
                    && preview
                        .frame_rect
                        .borrow()
                        .is_some_and(|rect| rect.contains(&event.position))
            });
        if on_preview {
            window.focus(&self.focus, cx);
        }
    }
}
