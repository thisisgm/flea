//! Keyboard focus within Trash stays inside its own strip and listing.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::g2::trash_browser) enum Pointer {
    Absent,
    Hover(gpui::Point<gpui::Pixels>),
    Quiet(gpui::Point<gpui::Pixels>),
}

impl Pointer {
    pub fn quiet(&mut self) {
        if let Self::Hover(at) = *self {
            *self = Self::Quiet(at);
        }
    }

    pub fn moved(&mut self, at: gpui::Point<gpui::Pixels>) -> bool {
        if *self == Self::Quiet(at) {
            return false;
        }
        *self = Self::Hover(at);
        true
    }
}

impl TrashPane {
    /// A key action from the generated table, while Trash holds the keyboard.
    pub fn action(&mut self, name: &str, repeat: bool, cx: &mut Context<Self>) {
        if self.interaction_held()
            && !matches!(name, "escape" | "parent" | "back" | "quit" | "windowNew")
        {
            return;
        }
        if matches!(name, "focusNext" | "focusPrevious") {
            self.host.view.arm.clear();
            return self.tab(name == "focusNext", cx);
        }
        if self.on_restore() && matches!(name, "open" | "activate") {
            if !repeat {
                self.restore_selection(cx);
            }
            return;
        }
        if self.on_empty() && matches!(name, "open" | "activate") {
            self.host.view.prepare(true);
            return self.pump(cx);
        }
        if matches!(name, "restoreAll" | "emptyTrash") {
            if !repeat {
                self.host.action(name);
                self.pump(cx);
            }
            return;
        }
        if name == "escape" && self.host.view.confirmation.is_none() && self.outside.escape_taken()
        {
            self.host.view.arm.clear();
            return self.pump(cx);
        }
        if matches!(
            name,
            "cursorDown" | "cursorUp" | "cursorFirst" | "cursorLast" | "pageDown" | "pageUp"
        ) {
            self.host.view.strip_focus = false;
        }
        let (now, keys) = (
            self.now(),
            Keys {
                arm: &self.keys.0,
                alone: &self.keys.1,
            },
        );
        let press = match name {
            "parent" | "back" => Press::Backspace,
            "reload" => Press::F5,
            other => Press::Action(other),
        };
        self.host
            .view
            .press(press, repeat, now, &self.catalog, keys);
        self.pointer.quiet();
        self.hover(None, cx);
        self.pump(cx);
    }

    /// The strip follows visual order: Restore, Empty Trash, then the list.
    fn tab(&mut self, forward: bool, cx: &mut Context<Self>) {
        if self.on_restore() {
            if forward {
                return self.focus_strip(self.empty_available(), cx);
            }
        } else if self.on_empty() {
            if forward {
                return self.focus_strip(false, cx);
            }
            if self.restore_available() {
                return self.focus_restore(cx);
            }
        } else if !forward {
            if self.empty_available() {
                return self.focus_strip(true, cx);
            }
            if self.restore_available() {
                return self.focus_restore(cx);
            }
        }
        self.host.view.strip_focus = false;
        self.outside.leave(forward);
        self.pump(cx);
    }

    /// Explicit Empty Trash and listing focus requests retain their original targets.
    pub fn focus_strip(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.interaction_held() {
            return;
        }
        self.restore.focused = false;
        self.host.view.strip_focus = on && self.empty_available();
        self.pump(cx);
    }

    /// The strip's back button: TrashView's root.close(), live through a review as the oracle's is.
    pub fn back_pressed(&mut self, cx: &mut Context<Self>) {
        if self.host.view.opened {
            self.host.view.close();
        }
        self.pump(cx);
    }

    pub fn empty_pressed(&mut self, cx: &mut Context<Self>) {
        if self.empty_available() {
            self.host.action("emptyTrash");
        }
        self.pump(cx);
    }

    pub fn click_row(&mut self, index: usize, toggle: bool, cx: &mut Context<Self>) {
        if self.interaction_held() {
            return;
        }
        self.outside.focus();
        let extend = if toggle {
            flea::ui_logic_trash_browser::selection::Extend::Toggle
        } else {
            flea::ui_logic_trash_browser::selection::Extend::No
        };
        self.host.view.strip_focus = false;
        self.host.view.choose(index as isize, extend);
        self.pump(cx);
    }
    pub fn right_click(&mut self, index: Option<usize>, x: f32, y: f32, cx: &mut Context<Self>) {
        if self.interaction_held() {
            return;
        }
        self.outside.focus();
        let view = &mut self.host.view;
        if let Some(index) = index {
            let marked = view
                .row_at(index)
                .is_some_and(|row| view.is_selected(&row.uri));
            if !marked {
                view.choose(
                    index as isize,
                    flea::ui_logic_trash_browser::selection::Extend::No,
                );
            }
        }
        let selection = index.is_some() || view.selected_count() > 0;
        self.open_menu(Anchor::Point(x, y), selection);
        self.pump(cx);
    }
    pub fn hover(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        let wash = crate::list::hover_wash::HoverWash::on(cx);
        if self.paint.borrow().hover != index || self.paint.borrow().hover_wash != wash {
            let mut paint = self.paint.borrow_mut();
            paint.hover = index;
            paint.hover_wash = wash;
            cx.notify();
        }
    }
    pub fn wheel(&mut self, dy: f32, cx: &mut Context<Self>) {
        if self.interaction_held() {
            return;
        }
        let (y, h) = (self.host.view.scroll_y + dy, self.host.view.height);
        self.host.view.set_viewport(y, h);
        self.pump(cx);
    }
}
