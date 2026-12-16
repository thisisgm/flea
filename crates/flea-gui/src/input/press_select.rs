use crate::{
    state::Shell,
    window::{input::pointer, startup::View},
};
use gpui::{MouseButton, MouseDownEvent};

impl Shell {
    /// Selects an unmarked row on press while preserving held selections for drag.
    pub(super) fn select_on_press(
        &mut self,
        side: usize,
        outline: Option<usize>,
        event: &MouseDownEvent,
    ) {
        // Columns move their cursor on press already, and a directory press there opens a column on release.
        if event.button != MouseButton::Left || event.click_count != 1 || self.view == View::Columns
        {
            return;
        }
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        let Some(press) = host.input.press.as_mut() else {
            return;
        };
        let row = press.row;
        if outline == Some(row) || host.selected.binary_search(&row).is_ok() {
            return;
        }
        let kind = if host.search.owner.session.reveals_on_activate() {
            "result"
        } else if host.pane.held.row(row).is_some_and(|facts| facts.dir) {
            "dir"
        } else {
            "file"
        };
        let effect = pointer("listing", kind, event).map(|binding| binding.effect);
        if !matches!(effect, Some("selectOnly" | "open")) {
            return;
        }
        press.selected_on_press = true;
        host.nav.clear_locating_size_marks();
        host.input.selection.only(&mut host.selected, row);
        host.nav.landed = None;
        // Leave the row under the pointer until release can reveal it.
        host.pane.cursor = row;
    }
}
