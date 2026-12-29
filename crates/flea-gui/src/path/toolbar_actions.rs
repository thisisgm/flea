//! What a press on the toolbar does, and where it last drew the pair that steps out of a page.
use crate::{
    state::Shell,
    window::{dispatch::Order, input::ActionEvent, navigate::Step, startup::View},
};
use gpui::{Context, Window};

/// The toolbar's actions on the folder itself, which a page over the folder turns off.
const FOLDER_ACTIONS: [&str; 7] = [
    "filter",
    "sortNext",
    "viewList",
    "viewColumns",
    "viewGrid",
    "togglePreview",
    "copyAddress",
];

impl Shell {
    /// Where the toolbar last drew Back and Up.
    pub(crate) fn toolbar_steps(&self, cx: &gpui::App) -> [Option<gpui::Bounds<gpui::Pixels>>; 2] {
        self.chrome.view.as_ref().map_or([None; 2], |chrome| {
            let frame = chrome.read(cx).frame.borrow();
            [0, 1].map(|at| {
                frame.controls[at]
                    .bounds
                    .filter(|_| frame.controls[at].visible)
            })
        })
    }

    pub(crate) fn chrome_action(
        &mut self,
        action: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The window's own buttons never wait for a card, a page or the listing.
        if self.window_control_action(action, window, cx) {
            return;
        }
        let side = self.focus_side;
        if self.held_cover(side, cx).is_some() {
            // These act on the folder a page hides, so they wait for it as their greyed marks show.
            if FOLDER_ACTIONS.contains(&action) {
                return;
            }
            // Search reads the folder, so it leaves the page over it first; a page that stays keeps the keys.
            if action == "search" {
                let _ = self.user_step(side, Step::Back, window, cx);
                if self.held_cover(side, cx).is_some() {
                    return;
                }
            }
        }
        if self.search_action(action, window, cx) {
            return;
        }
        if action == "viewDual" {
            self.choose_settings_view(View::Dual, window, cx);
            return;
        }
        if self.settings_action(action, window, cx) {
            return;
        }
        if action == "pathBar" {
            self.sync_chrome(window, cx);
            if let Some(chrome) = &self.chrome.view {
                let path = chrome.read_with(cx, |view, _| view.path.clone());
                path.update(cx, |view, cx| view.open(window, cx));
            }
            return;
        } else if action == "copyAddress" {
            self.copy_address(cx);
        } else if action == "sidebar" {
            self.toggle_sidebar(window, cx);
            self.sync_chrome(window, cx);
            return;
        } else if let Some(step) = match action {
            "back" => Some(Step::Back),
            "up" => Some(Step::Up),
            _ => None,
        } {
            let _ = self.user_step(self.focus_side, step, window, cx);
        } else {
            let Some(host) = &self.panes[self.focus_side] else {
                return;
            };
            let event = ActionEvent {
                action,
                context: self.keyboard.context,
                pair_armed: false,
                seat: flea::keys::sequence::Seat {
                    listing: host.pane.held.listing as u64,
                    cursor: host.pane.cursor,
                    view: self.view as u64,
                    focus: self.focus_side as u64,
                    ..Default::default()
                },
            };
            self.dispatch(Order::Action(event), window, cx);
        }
        window.focus(&self.overlay_return_focus(cx), cx);
    }
}
