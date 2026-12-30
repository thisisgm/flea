//! The dd pair and where a trash key goes: Trash, the permanent review where there is none, or a refusal in a read-only folder.
use super::{Held, ARM_OWNER};
use crate::state::Shell;
use flea::{
    keys::sequence::Seat, ui_logic_file_ops::trash, ui_logic_status_feedback::status::Hint,
};
use gpui::Context;

impl Held {
    pub(crate) fn armed_at_side(&self, side: usize) -> u64 {
        self.seat
            .filter(|seat| seat.focus == side as u64)
            .map_or(0, |_| self.arm.stamp)
    }

    pub(crate) fn refresh_arm(&mut self, seat: Seat, same_scope: bool, same_targets: bool) {
        let Some(previous) = self.seat else { return };
        if !same_scope || !same_targets {
            self.disarm();
        } else if previous.listing != seat.listing {
            if let Some(next) = previous.refreshed(seat) {
                self.seat = Some(next);
            } else {
                self.disarm();
            }
        } else if previous != seat {
            self.disarm();
        }
    }

    pub(crate) fn live(&self, now: u64) -> bool {
        self.arm.live(now)
    }
}

impl Shell {
    // Trash.js arm: the first press says what a second press inside ARM_MS does, the second trashes.
    pub(super) fn fileops_arm(&mut self, side: usize, seat: Seat, cx: &mut Context<Self>) {
        let Some(host) = self.panes[side].as_ref() else {
            return;
        };
        if self.fileops_route(side, &host.path) != trash::Route::Trash {
            self.operations.fileops.disarm();
            self.keyboard.disarm();
            return self.fileops_no_trash(side, cx);
        }
        let now = host.pane.now();
        let held = &mut self.operations.fileops;
        // A pair belongs to one listing, cursor, view and pane; a press anywhere else arms again.
        if held.seat != Some(seat) {
            held.arm.disarm();
        }
        held.seat = Some(seat);
        if held.arm.press(now) == trash::Press::Act {
            held.seat = None;
            self.keyboard.clear_sequence_row();
            self.status_messages(cx, |messages, now| messages.owner_stamp(0, now));
            return self.fileops_trash(side, None, cx);
        }
        let stamp = held.arm.stamp;
        if let Some(host) = self.panes[side].as_ref() {
            self.keyboard.capture_sequence_row(host);
        }
        let rows = self.fileops_target_count(side);
        let prompt = trash::trash_prompt(&self.locale.catalog, &self.fileops_preset(), rows);
        if let Some(host) = self.panes[side].as_mut() {
            host.status = prompt.clone().into();
        }
        self.status_messages(cx, |messages, now| {
            messages.set_arm_owner(ARM_OWNER, stamp, now);
            messages.say_arm(&prompt, trash::ARM_MS, now);
        });
        cx.notify();
    }

    // Count Trash targets without cloning the selection vector (important at 100k marks).
    fn fileops_target_count(&self, side: usize) -> usize {
        let Some(host) = self.panes[side].as_ref() else {
            return 0;
        };
        if !host.selected.is_empty() {
            return match host.filter.shown.as_deref() {
                None => host.selected.len(),
                Some(shown) if host.selected.len() <= shown.len() => host
                    .selected
                    .iter()
                    .filter(|&&index| host.row_shown(index))
                    .count(),
                Some(shown) => shown
                    .iter()
                    .filter(|&&index| host.selected.binary_search(&index).is_ok())
                    .count(),
            };
        }
        let held = &host.pane.held;
        usize::from(
            held.total > 0
                && held.row(host.pane.cursor).is_some()
                && host.row_shown(host.pane.cursor),
        )
    }

    // Focus.js: a read-only folder has no Trash either (Mounts.trashable with the listed "w"), and a gvfs one reviews a permanent delete.
    pub(super) fn fileops_route(&self, side: usize, base: &str) -> trash::Route {
        let writable = self.panes[side]
            .as_ref()
            .and_then(|host| host.backend.as_ref())
            .is_none_or(|backend| backend.dir_writable(base));
        trash::delete_route(
            flea::ui_logic_device_rail::mounts::trashable(base, None),
            writable,
        )
    }

    // Focus.js trashRefused: the key refuses in the error role before arming, naming the key that still deletes.
    pub(super) fn fileops_no_trash(&mut self, side: usize, cx: &mut Context<Self>) {
        let text = self.locale.catalog.tr("feedback.no_trash");
        if let Some(host) = self.panes[side].as_mut() {
            host.status = text.clone().into();
        }
        self.status_messages(cx, |messages, now| {
            messages.say_placed(&text, Hint::Deletes, now)
        });
        cx.notify();
    }
}
