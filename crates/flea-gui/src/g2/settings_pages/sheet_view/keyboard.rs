//! The sheet's drawn keyboard: where it fits, what the held modifiers and looked-up chords make of it.
//!
//! Caps distinguish unbound, bound, custom and active keys.
//! Small windows retain the complete editor below a compact notice.
use super::super::geometry::CLAMP;
use super::super::input::Host;
use super::{Hover, SheetView, EDIT_ROW, PAD, SHEET_H, STACK_GAP, TITLE_H};
use crate::window::input::modifiers as mask;
use flea::keys::physical::{ROWS, WIDTH};
use flea::keys::{ALT, CONTROL, SUPER};
use flea::ui_logic_settings_pages::sheet_keyboard::{Look, SheetKeyboard};
use gpui::{
    prelude::*, Context, Div, KeyDownEvent, KeyUpEvent, ModifiersChangedEvent, Stateful, Window,
};

#[path = "caps.rs"]
mod caps;
#[path = "corner.rs"]
mod corner;
#[path = "heads.rs"]
mod heads;
#[path = "held.rs"]
mod held;
#[cfg(test)]
#[path = "keyboard_size_tests.rs"]
mod size_tests;

/// The key unit's bounds at text size 14, both scaled by the text size: the keyboard shrinks to fit a narrow window
/// and leaves it below the smallest unit, where its legends would read smaller than the text around them.
const MAX_UNIT: f32 = 40.;
const MIN_UNIT: f32 = 28.;
/// The function row's extra distance from the main block.
const ROW_GAP: f32 = 10.;
const TRAY_PAD: f32 = 8.;
const DESKTOP_MARGIN: f32 = 24.;
const CAP_GAP: f32 = 4.;
/// The shortest list a keyboard leaves below it: eight rows, so the sheet stays a list first.
const LIST_ROWS: f32 = 8.;
/// Keys the field edits with any modifier while it holds text, as it does without a keyboard.
const FIELD_KEYS: [&str; 6] = ["backspace", "delete", "left", "right", "home", "end"];
/// The clipboard and select-all keys the field takes with Ctrl alone.
const FIELD_CTRL_KEYS: [&str; 4] = ["a", "c", "x", "v"];

/// The drawn keyboard's height at this key unit: its rows and the function row's gap.
fn keyboard_height(unit: f32) -> f32 {
    f32::from(ROWS) * unit + ROW_GAP - CAP_GAP
}

/// The drawn keyboard's width at this key unit.
fn keyboard_width(unit: f32) -> f32 {
    WIDTH * unit - CAP_GAP
}

/// The card's chrome around the keyboard and the list, as the sheet stacks it.
fn chrome() -> f32 {
    2. + 2. * (PAD + TRAY_PAD) + TITLE_H + 1. + 5. * STACK_GAP + super::controls::CONTROLS_H + 16.
}

impl SheetView {
    pub(in crate::g2::settings_pages) fn keyboard_looks(
        &self,
        keyboard: &SheetKeyboard,
    ) -> Vec<Look> {
        let sheet = &self.sheet;
        let layer = sheet.bindings.layer;
        if matches!(self.edit, super::Edit::Conflict { .. }) {
            return keyboard.pressed(sheet.held, sheet.chord);
        }
        if let Some(action) = self.edit.target() {
            return keyboard.recording(action, layer, sheet.held, sheet.chord);
        }
        if self.editing() {
            return keyboard.looks(0, None);
        }
        if sheet.held != 0 || sheet.chord.is_some() {
            if let Some(Hover::Binding { mask, cap }) = sheet.hover {
                return keyboard.pressed(mask, Some(cap));
            }
            return keyboard.looks(sheet.layer(), sheet.chord);
        }
        if let Some(cap) = sheet.bindings.over {
            return keyboard.layer_looks(layer, Some(cap));
        }
        match &sheet.hover {
            Some(Hover::Result(index)) => {
                if let Some(row) = sheet.ranked.get(*index) {
                    return keyboard.looks_for(&row.action, layer);
                }
            }
            Some(Hover::Action(action)) => return keyboard.looks_for(action, layer),
            _ => {}
        }
        if sheet.bindings.inspect.is_none()
            && sheet.chosen()
            && let Some(row) = sheet.ranked.get(sheet.cursor)
        {
            return keyboard.looks_for(&row.action, layer);
        }
        keyboard.layer_looks(layer, sheet.bindings.inspect)
    }

    /// The window below the title bar it draws itself.
    pub(super) fn room(&self, window: &Window) -> gpui::Size<gpui::Pixels> {
        let mut size = window.viewport_size();
        size.height = (size.height - self.band).max(gpui::px(0.));
        size
    }

    /// The key unit this window fits, or none when it is too small for a keyboard above a usable list.
    pub(super) fn unit(&self, window: &Window) -> Option<f32> {
        self.sheet.keyboard.as_ref()?;
        let size = self.room(window);
        let room_w = f32::from(size.width) - 2. * CLAMP;
        let room_h = f32::from(size.height) - 2. * DESKTOP_MARGIN;
        let wide = (room_w - 2. * (PAD + TRAY_PAD) - 2. + CAP_GAP) / WIDTH;
        // A short window shrinks the keys too, so the list below keeps its eight rows.
        let tall = (room_h - chrome() - LIST_ROWS * EDIT_ROW - super::result_heading(0) - ROW_GAP
            + CAP_GAP)
            / f32::from(ROWS);
        let scale = super::fit::text_scale(&self.typeface);
        // An even pitch keeps both half-unit function-row gaps pixel-identical.
        let unit = (wide.min(tall).min(MAX_UNIT * scale) / 2.).floor() * 2.;
        (unit >= MIN_UNIT * scale).then_some(unit)
    }

    /// A keyboard is known but the window is too small to draw it, so show the list alone.
    pub(super) fn too_small(&self, window: &Window) -> bool {
        self.sheet.keyboard.is_some() && self.unit(window).is_none()
    }

    /// The card around a keyboard: as wide as the keyboard, as tall as the window lets the list grow, centered.
    pub(super) fn keyboard_card(&self, window: &Window) -> Option<(f32, f32, f32, f32)> {
        let size = self.room(window);
        let (width, height) = (f32::from(size.width), f32::from(size.height));
        let unit = self.unit(window)?;
        let card_w = (keyboard_width(unit) + 2. * (PAD + TRAY_PAD) + 2.).ceil();
        let card_h = (height - 2. * DESKTOP_MARGIN)
            .min(SHEET_H + keyboard_height(unit) + 2. * TRAY_PAD + STACK_GAP);
        Some((
            ((width - card_w) / 2.).floor(),
            ((height - card_h) / 2.).floor(),
            card_w,
            card_h,
        ))
    }

    /// The card this window draws: around the keyboard or the list alone.
    pub(super) fn card(&self, window: &Window) -> (f32, f32, f32, f32) {
        self.keyboard_card(window).unwrap_or_else(|| {
            super::fit::for_sheet(
                &self.sheet,
                &self.typeface,
                self.key_col,
                self.room(window),
                window,
            )
        })
    }

    /// The keyboard's own listeners on the sheet's ground: held modifiers, and a looked-up key let go.
    pub(super) fn listen(ground: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        ground
            .on_modifiers_changed(cx.listener(Self::modifiers_changed))
            .on_key_up(cx.listener(Self::key_up))
    }

    /// The list's height under the keyboard, for the held rows each column can show.
    fn list_room(&self, window: &Window) -> Option<f32> {
        let unit = self.unit(window)?;
        let (_, _, _, card_h) = self.keyboard_card(window)?;
        Some(card_h - chrome() - keyboard_height(unit))
    }

    /// The search is open: Ctrl+F opened it, or the field holds text.
    pub(in crate::g2::settings_pages) fn searching(&self) -> bool {
        self.sheet.is_palette()
            || self.sheet.typing
            || !self.sheet.query.is_empty()
            || !self.editor.entry.text.is_empty()
    }

    /// Where the field waits at rest for the first typed key: below the keyboard when one is drawn.
    pub(super) fn field_top(&self, window: &Window) -> f32 {
        let band = self
            .unit(window)
            .map_or(0., |unit| keyboard_height(unit) + 2. * TRAY_PAD + STACK_GAP);
        PAD + TITLE_H + 1. + 2. * STACK_GAP + band
    }

    /// Leaves the search for the keyboard: the field empties and keys look themselves up again.
    pub(super) fn stop_typing(&mut self) {
        self.sheet.typing = false;
        // An input method's uncommitted text goes with it, so the field is empty and the keys look up again.
        self.editor.clear();
        self.sheet.query_changed(String::new());
        self.sync_editor();
    }

    /// The held modifiers changed: the keyboard and the held list follow them, except while the search types.
    pub(super) fn modifiers_changed(
        &mut self,
        event: &ModifiersChangedEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut held = mask(event.modifiers);
        // While searching, Shift alone is a capital letter, not a layer to show.
        if held == flea::keys::SHIFT && self.searching() && !self.editing() {
            held = 0;
        }
        if matches!(self.edit, super::Edit::Conflict { .. }) {
            return;
        }
        if self.sheet.keyboard.is_some() && held != self.sheet.held {
            if self.editing() {
                self.sheet.held = held;
            } else {
                self.sheet.hold(held);
            }
            cx.notify();
        }
    }

    /// Over a keyboard every key looks itself up while it is held, never runs and never types; Ctrl+F opens the search,
    /// and Escape or Ctrl+F again returns to the keyboard. While searching, keys type and edit as they do without a
    /// keyboard, and a Ctrl, Alt or Super chord off the field's own editing keys is still looked up.
    pub(in crate::g2::settings_pages) fn chord_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.sheet.keyboard.is_none() {
            return false;
        }
        let keystroke = &event.keystroke;
        let key = keystroke.key.as_str();
        // A held key's own repeats stay with it; any other key ends its look-up.
        if let Some(pressed) = self.sheet.pressed {
            let us = keystroke.us_key.as_deref();
            let keyboard = self.sheet.keyboard.as_ref();
            if keyboard.and_then(|keyboard| keyboard.cap_of(key, us)) == Some(pressed) {
                return true;
            }
            self.sheet.pressed = None;
            self.sheet.chord = None;
            cx.notify();
        }
        // The window's state keeps the Shift a symbol key drops; the event's carries a press the window has not seen yet.
        let held = mask(window.modifiers()) | mask(keystroke.modifiers);
        let chorded = held & (CONTROL | ALT | SUPER) != 0;
        let ctrl_alone = held == CONTROL;
        let searching = self.searching();
        if !searching && held == 0 && matches!(key, "up" | "down") {
            self.sheet.typing = true;
            self.sheet.key(key, "");
            cx.notify();
            return true;
        }
        if ctrl_alone && key == "f" {
            // Holding Ctrl+F opens or closes the search once, not again on every repeat.
            if event.is_held {
                return true;
            }
            if searching {
                self.stop_typing();
            } else {
                // The search opens on every binding, narrowed as words are typed.
                self.sheet.typing = true;
                self.sheet.bindings.inspect = None;
                self.sheet.bindings.layer = 0;
                self.sheet.chord = None;
                self.sheet.query_changed(String::new());
            }
            window.focus(&self.focus, cx);
            cx.notify();
            return true;
        }
        if key == "escape"
            && !searching
            && (self.sheet.bindings.inspect.is_some() || self.sheet.bindings.layer != 0)
        {
            self.sheet.toggle_layer(0);
            cx.notify();
            return true;
        }
        if key == "escape" {
            // A held Escape leaves the search once; its repeats don't go on to close the sheet.
            if event.is_held {
                return true;
            }
            if !searching {
                return false;
            }
            self.stop_typing();
            window.focus(&self.focus, cx);
            cx.notify();
            return true;
        }
        let editing = FIELD_KEYS.contains(&key) || (ctrl_alone && FIELD_CTRL_KEYS.contains(&key));
        if searching && (!chorded || editing) {
            return false;
        }
        // A key the keyboard does not draw does nothing here: it neither types nor runs.
        if !self.too_small(window)
            && self.sheet.look_up(key, keystroke.us_key.as_deref(), held)
            && held == 0
        {
            self.sheet.pressed = self.sheet.chord;
        }
        cx.notify();
        true
    }

    /// Letting go of the key that looked itself up returns the sheet to what the held modifiers show.
    pub(in crate::g2::settings_pages) fn key_up(
        &mut self,
        event: &KeyUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.edit, super::Edit::Conflict { .. }) {
            return;
        }
        let keystroke = &event.keystroke;
        if self
            .sheet
            .release(&keystroke.key, keystroke.us_key.as_deref())
        {
            cx.notify();
        }
    }
}
