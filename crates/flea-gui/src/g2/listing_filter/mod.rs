//! Filter040, the name filter over the whole listing: the controller behind `filter::PaneSeam`, the `wire` answer, the key line, the strip and the washed runs.
mod buttons;
#[cfg(test)]
mod elide_tests;
pub mod filter;
#[cfg(test)]
mod i18n_fit_tests;
#[cfg(test)]
mod i50_query_tests;
pub(crate) mod input;
pub mod keys;
pub mod present;
pub mod strip;
#[cfg(test)]
mod tests_ahead;
#[cfg(test)]
mod tests_flow;
#[cfg(test)]
mod tests_scope;
#[cfg(test)]
mod tests_strip;
#[cfg(test)]
mod tests_wire;
pub mod wire;

use gpui::{div, prelude::*, Context, IntoElement, Render, Window};
use std::{cell::RefCell, rc::Rc};

/// The strip as a view for `Slots::strips`; the owner rewrites `state.text` and notifies when the filter moves.
pub struct StripView {
    pub state: Rc<RefCell<strip::StripState>>,
    /// The pane the buttons act on.
    pub(crate) owner: Option<crate::accessibility::PaneOwner>,
}

impl Render for StripView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .relative()
            .child(strip::StripElement::for_pane(Rc::clone(&self.state)))
            .children(self.buttons(window, cx).into_iter().flatten())
    }
}
