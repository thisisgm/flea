//! The existing filter menu card handles both keyboard and pointer choices.
use super::chrome::{ChipMenu, MENU_INSET};
use crate::g2::context_menus::{lines::Env, menu::Outcome};
use gpui::{
    Context, EventEmitter, KeyDownEvent, MouseDownEvent, MouseMoveEvent, ScrollEvent, Window,
};

#[derive(Clone, Debug)]
pub struct FilterChosen(pub i64);
impl EventEmitter<FilterChosen> for ChipMenu {}

impl ChipMenu {
    fn env(&self) -> Env<'_> {
        Env {
            catalog: &self.catalog,
            preset: "default",
            key_hints: true,
            typeface: &self.typeface,
            inset: MENU_INSET,
        }
    }

    // PickerFilter.qml opens with the caller's active filter already under the cursor.
    pub fn select_chip(
        &mut self,
        chips: &[flea::ui_logic_picker_listing::request::Chip],
        index: i64,
        window: &Window,
    ) {
        let env = self.env();
        for _ in 0..chips
            .iter()
            .position(|chip| chip.index == index)
            .unwrap_or(0)
        {
            self.menu
                .borrow_mut()
                .act("cursorDown", None, "chips", &env, window);
        }
    }

    fn chosen(outcome: Outcome) -> Option<i64> {
        match outcome {
            Outcome::Fire { action, .. } => action.strip_prefix("chip:")?.parse().ok(),
            _ => None,
        }
    }

    pub fn key(&mut self, event: &KeyDownEvent, window: &Window) -> Option<i64> {
        let action = match event.keystroke.key.as_str() {
            "down" => "cursorDown",
            "up" => "cursorUp",
            "enter" | "space" => "open",
            "escape" => "escape",
            _ => return None,
        };
        let env = self.env();
        Self::chosen(
            self.menu
                .borrow_mut()
                .act(action, None, "chips", &env, window),
        )
    }

    // Only the left button chooses; any other press closes the card without choosing.
    pub(super) fn press(
        &mut self,
        event: &MouseDownEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let env = self.env();
        let outcome = self
            .menu
            .borrow_mut()
            .press(event, None, "chips", &env, window);
        if let Some(index) = Self::chosen(outcome) {
            cx.emit(FilterChosen(index));
        }
        cx.notify();
    }

    // The pointer takes the row under it, as every other menu card does.
    pub(super) fn hover(
        &mut self,
        event: &MouseMoveEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let env = self.env();
        let (x, y) = (f32::from(event.position.x), f32::from(event.position.y));
        if self.menu.borrow_mut().pointer_moved(x, y, &env, window) == Outcome::Redraw {
            cx.notify();
        }
    }

    pub(super) fn scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        if self.menu.borrow_mut().scroll(event) != Outcome::Nothing {
            cx.notify();
        }
    }
}
