//! The stand-in frame: the card, its title, its controls and its buttons, drawn to the boards.
use super::*;
use crate::g2::status_feedback::caption::Tracked;
use gpui::{
    div, prelude::*, px, relative, AnyElement, App, Div, FontWeight, Pixels, Stateful, Window,
};
use std::rc::Rc;

/// Draws a card centred with no scrim, until op1's shell replaces it.
pub struct StandIn;

impl Card {
    pub(crate) fn mask_keyboard_focus(&mut self, active: bool) {
        if active {
            return;
        }
        for button in &mut self.buttons {
            button.focused = false;
        }
        for block in &mut self.body {
            match block {
                Block::Field(field) => field.focused = false,
                Block::CheckLine { check, .. } => check.focused = false,
                Block::Apps(rows, _) => {
                    for row in rows {
                        if let AppRow::App { cursor, .. } = row
                            && *cursor == Cursor::Focused
                        {
                            *cursor = Cursor::Waiting;
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

impl Draw<'_> {
    pub(super) fn wired(
        &self,
        control: Control,
        element: gpui::Stateful<Div>,
    ) -> gpui::Stateful<Div> {
        let id = match control {
            Control::Field => "field".into(),
            Control::Check(at) => format!("check:{at}"),
            Control::Button(at) => format!("button:{at}"),
            Control::Clear => "clear".into(),
            Control::Applications => "applications".into(),
            Control::Application(at) => format!("application:{at}"),
        };
        let element = if let Some(measure) = self.measure {
            measure.observe(self.track(element.relative(), &id), &id)
        } else {
            element
        };
        let element = match self.probe {
            Some(probe) => probe.track(element, id),
            None => element,
        };
        match self.wire {
            Some(wire) => wire(control, element),
            None => element,
        }
    }

    pub(super) fn px(&self, board: f32) -> Pixels {
        px(board * self.s)
    }

    pub(super) fn text(&self, size: f32) -> Div {
        div().text_size(self.px(size)).whitespace_nowrap()
    }

    pub(super) fn hairline(&self) -> Div {
        div().h(px(1.)).flex_none().bg(self.t.rule)
    }

    pub(super) fn check(&self, check: Check) -> AnyElement {
        let colors = self.t.controls;
        let shape =
            crate::controls::checkbox(colors, self.corner, self.px(CHECK), check.value != Tri::Off);
        match check.value {
            Tri::On => shape.child(glyph(Glyph::Check, 12. * self.s, colors.on_accent)),
            Tri::Mixed => shape.child(div().w(self.px(8.)).h(self.px(2.)).bg(colors.on_accent)),
            Tri::Off => shape,
        }
        .into_any_element()
    }

    pub(super) fn check_target(
        &self,
        target: Stateful<Div>,
        check: Check,
        label: String,
        bleed: bool,
    ) -> Stateful<Div> {
        let colors = self.t.controls;
        let row = crate::controls::focus_row(target, colors, self.corner, check.focused && !bleed);
        let row = crate::controls::hover_row(row, colors, check.focused, true);
        let toggled = match check.value {
            Tri::On => gpui::accesskit::Toggled::True,
            Tri::Mixed => gpui::accesskit::Toggled::Mixed,
            Tri::Off => gpui::accesskit::Toggled::False,
        };
        crate::accessibility::checkbox(row, label, toggled, true)
            .when(check.focused, |row| row.aria_active_descendant())
    }

    pub(super) fn caption(&self, text: &str, line: f32, color: Hsla) -> Tracked {
        Tracked::caption(
            text,
            self.language,
            self.typeface.font.clone(),
            self.px(CAPTION),
            self.px(line),
            color,
        )
    }

    pub(super) fn label(&self, text: &str) -> Div {
        self.text(CAPTION)
            .line_height(self.px(14.))
            .mb(self.px(5.))
            .text_color(self.t.muted)
            .child(self.caption(text, 14., self.t.muted))
    }

    pub(super) fn button(&self, button: &Button, at: usize) -> Stateful<Div> {
        let base = self
            .text(BOARD_BODY)
            .id(("op3-button", at))
            .h(px(crate::controls::button_height(f32::from(
                self.px(BOARD_BODY),
            ))))
            .px(px(crate::controls::button_pad(self.s)))
            .flex()
            .items_center()
            .child(crate::controls::center_control_label(
                div().child(button.label.clone()),
                self.px(BOARD_BODY),
            ));
        let state = flea::ui_logic_file_ops::card::ButtonState {
            primary: button.primary,
            focused: button.focused,
            disabled: !button.enabled,
            ..Default::default()
        };
        let base = crate::controls::dialog_button(base, self.t.controls, self.corner, state);
        crate::accessibility::button(base, button.label.clone(), None, button.enabled)
            .when(button.focused && button.enabled, |button| {
                button.aria_active_descendant()
            })
    }
}

impl DialogShell for StandIn {
    fn present(
        &self,
        card: &Card,
        palette: &Palette,
        typeface: &Typeface,
        corner: f32,
        room: f32,
    ) -> AnyElement {
        present(card, palette, typeface, corner, room, None, None)
    }
}

impl DialogShell for OpenWithShell<'_> {
    fn present(
        &self,
        card: &Card,
        palette: &Palette,
        typeface: &Typeface,
        corner: f32,
        room: f32,
    ) -> AnyElement {
        let live = Live {
            wire: self.wire,
            surface: Some(self.surface),
            mount: None,
            measure: Some(self.measure),
            scroll: None,
        };
        present(card, palette, typeface, corner, room, Some(&live), None)
    }
}

impl StandIn {
    pub fn present_pressable(
        &self,
        card: &Card,
        palette: &Palette,
        typeface: &Typeface,
        corner: f32,
        room: f32,
        press: impl Fn(&usize, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        self.present_pressable_observed(card, palette, typeface, corner, room, (press, None))
    }
    /// The same card with live buttons: a click on one reports its index, as Enter on it would press it.
    pub(crate) fn present_pressable_observed(
        &self,
        card: &Card,
        palette: &Palette,
        typeface: &Typeface,
        corner: f32,
        room: f32,
        controls: (
            impl Fn(&usize, &mut Window, &mut App) + 'static,
            Option<&crate::ipc::card_geometry::CardGeometry>,
        ),
    ) -> AnyElement {
        let (press, probe) = controls;
        let press = Rc::new(press);
        let enabled: Vec<bool> = card.buttons.iter().map(|button| button.enabled).collect();
        // A disabled button draws as before but takes no click.
        let wire = move |control, element: Stateful<Div>| match control {
            Control::Button(at) if enabled.get(at).copied().unwrap_or(false) => {
                let press = press.clone();
                element.on_click(move |_, window, cx| press(&at, window, cx))
            }
            _ => element,
        };
        let live = Live {
            wire: &wire,
            surface: None,
            mount: None,
            measure: None,
            scroll: None,
        };
        present(card, palette, typeface, corner, room, Some(&live), probe)
    }
}

impl DialogShell for Interactive<'_> {
    fn present(
        &self,
        card: &Card,
        palette: &Palette,
        typeface: &Typeface,
        corner: f32,
        room: f32,
    ) -> AnyElement {
        let live = Live {
            wire: self.wire,
            surface: Some(self.surface),
            mount: self.mount,
            measure: None,
            scroll: None,
        };
        present(card, palette, typeface, corner, room, Some(&live), None)
    }
}

impl Interactive<'_> {
    pub(crate) fn present_observed(
        &self,
        card: &Card,
        palette: &Palette,
        typeface: &Typeface,
        corner: f32,
        room: f32,
        controls: (
            &crate::ipc::card_geometry::CardGeometry,
            &gpui::ScrollHandle,
        ),
    ) -> AnyElement {
        let (probe, scroll) = controls;
        let live = Live {
            wire: self.wire,
            surface: Some(self.surface),
            mount: self.mount,
            measure: None,
            scroll: Some(scroll),
        };
        present(
            card,
            palette,
            typeface,
            corner,
            room,
            Some(&live),
            Some(probe),
        )
    }
}

/// The one live path every card takes: its wired controls, and the window's surface and mounted field where it has them.
struct Live<'a> {
    wire: &'a Wire,
    surface: Option<Hsla>,
    mount: Option<&'a Mount>,
    measure: Option<&'a crate::g2::file_ops::measured::Frame>,
    scroll: Option<&'a gpui::ScrollHandle>,
}

mod frame;
use frame::present;

#[path = "pressable.rs"]
mod pressable;
pub use pressable::Probed;
