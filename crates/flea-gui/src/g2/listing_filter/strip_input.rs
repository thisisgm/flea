//! Mounted platform input adapter shared by the filter and fuzzy jump strips.
use gpui::{App, Bounds, Pixels, Window};
use std::{cell::RefCell, rc::Rc};

/// Mounted platform input adapter for either the filter or the fuzzy jump strip.
pub(crate) enum StripInput {
    Filter(gpui::Entity<super::super::input::FilterInput>),
    Jump(gpui::Entity<crate::g2::listing_jump::input::JumpInput>),
}

macro_rules! on_strip_input {
    ($self:expr, $input:ident => $body:expr) => {
        match $self {
            StripInput::Filter($input) => $body,
            StripInput::Jump($input) => $body,
        }
    };
}

impl StripInput {
    pub(crate) fn focused(&self, window: &Window, cx: &App) -> bool {
        on_strip_input!(self, i => i.read(cx).focused(window, cx))
    }

    pub(crate) fn entry(&self, cx: &App) -> Rc<RefCell<crate::path::entry::Entry>> {
        on_strip_input!(self, i => Rc::clone(&i.read(cx).entry))
    }

    pub(crate) fn owner_side(&self, cx: &App) -> (gpui::WeakEntity<crate::state::Shell>, usize) {
        on_strip_input!(self, i => {
            let a = i.read(cx);
            (a.owner.clone(), a.side)
        })
    }

    pub(crate) fn register(
        &self,
        focus: &gpui::FocusHandle,
        room: Bounds<Pixels>,
        hit: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        on_strip_input!(self, i => {
            window.handle_input(focus, gpui::ElementInputHandler::new(room, i.clone()), cx);
            crate::strips::query_input::on_press(i.clone(), hit, window);
        });
    }
}
