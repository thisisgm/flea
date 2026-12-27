//! Copy To / Move To from a keyboard shortcut (Commander F5/F6 or any user binding):
//! snapshots the focused pane's target rows and opens the existing Copy To / Move To card
//! pre-filled with the opposite pane's path in Dual Pane, or the current folder otherwise.
use crate::{
    state::Shell,
    window::{pane::PaneHost, startup::View},
};
use flea::ui_logic_file_ops::{Event, Reply};
use gpui::{Context, Window};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CopyOtherOp {
    Copy,
    Move,
}

#[derive(Clone, Debug)]
pub(crate) struct PendingCopyOther {
    pub(crate) id: u64,
    pub(crate) op: CopyOtherOp,
    pub(crate) listing: usize,
    pub(crate) dest: String,
}

fn pane_folder(host: &PaneHost) -> &str {
    let from = &host.search.owner.session.from;
    if host.recent.on && !host.recent.from.is_empty() {
        &host.recent.from
    } else if host.search.owner.active() && !host.search.owner.session.leaving && !from.is_empty() {
        from
    } else {
        &host.path
    }
}

impl Shell {
    pub(super) fn copy_other_destination(&self, side: usize) -> Option<String> {
        let current = self.panes[side].as_ref()?;
        if self.view == View::Dual {
            let other = 1 - side;
            if let Some(other_host) = self.panes[other].as_ref() {
                let path = pane_folder(other_host);
                if !path.is_empty() {
                    return Some(path.to_owned());
                }
            }
        }
        Some(pane_folder(current).to_owned())
    }

    pub(super) fn fileops_copy_other(
        &mut self,
        side: usize,
        op: CopyOtherOp,
        cx: &mut Context<Self>,
    ) {
        let Some(dest) = self.copy_other_destination(side) else {
            return;
        };
        let (listing, rows) = match self.fileops_targets(side) {
            Ok(targets) => targets,
            Err(text) => return self.fileops_say(side, &text, false, cx),
        };
        let cursor = self.panes[side].as_ref().map_or(0, |host| {
            if host.row_shown(host.pane.cursor) {
                host.pane.cursor
            } else {
                rows[0]
            }
        });
        self.retire_copy_other(cx);
        self.menu.sequence += 1;
        let id = self.menu.sequence;
        self.operations.fileops.copying_other[side] = Some(PendingCopyOther {
            id,
            op,
            listing,
            dest,
        });
        let line = format!(
            concat!(
                r#"{{"c":"menuaction","op":"snapshot","id":{},"listing":{},"#,
                r#""rows":[{}],"cursor":{}}}"#,
            ),
            id,
            listing,
            super::numbers(&rows),
            cursor
        );
        self.fileops_send(side, line, cx);
    }

    pub(in crate::window::dispatch) fn fileops_copy_other_reply(
        &mut self,
        side: usize,
        line: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(Event::MenuAction(reply)) = flea::ui_logic_file_ops::parse(line) else {
            return false;
        };
        let Some(pending) = self
            .operations
            .fileops
            .copying_other
            .get_mut(side)
            .and_then(|slot| {
                slot.take_if(|pending| pending.id == reply.id && reply.op == "snapshot")
            })
        else {
            return false;
        };
        if !reply.ok {
            self.fileops_copy_other_refused(side, &reply, cx);
            return true;
        }
        let current = (side == 0 || self.view == View::Dual)
            && self.focus_side == side
            && self.focus.is_focused(window)
            && self.keyboard.context == flea::keys::Context::Listing
            && !self.query_owns_pane_keys(side)
            && !self.modal_card_holds_keyboard(cx)
            && !self.quick_look_open(cx)
            && !self.menu_opened()
            && self.rename.edit.is_none()
            && !self.trash_opened(cx)
            && self.panes[side]
                .as_ref()
                .is_some_and(|host| !host.pane.busy() && host.pane.held.listing == pending.listing);
        if !current {
            self.close_copy_other_snapshot(side, pending.id, cx);
            return true;
        }
        if self
            .overlay
            .as_ref()
            .is_some_and(|overlay| overlay.read_with(cx, |overlay, _| overlay.owner != Some(side)))
        {
            self.close_overlay(window, cx);
        }
        let Some(view) = self.operation_overlay(side, window, cx) else {
            self.close_copy_other_snapshot(side, pending.id, cx);
            return true;
        };
        view.update(cx, |overlay, cx| {
            overlay.model.held_listing = pending.listing as u64;
            overlay.copy_to(
                pending.id,
                pending.op == CopyOtherOp::Move,
                &pending.dest,
                cx,
            );
        });
        self.show_operation(&view, cx);
        self.focus_operation_mount(window, cx);
        if let Some(overlay) = &self.overlay {
            overlay.update(cx, |overlay, cx| overlay.sync_focus(window, cx));
        }
        self.flush_operations(side, cx);
        cx.notify();
        true
    }

    pub(crate) fn retire_copy_other(&mut self, cx: &mut Context<Self>) {
        for side in 0..self.operations.fileops.copying_other.len() {
            if let Some(pending) = self.operations.fileops.copying_other[side].take() {
                self.close_copy_other_snapshot(side, pending.id, cx);
            }
        }
    }

    fn close_copy_other_snapshot(&mut self, side: usize, id: u64, cx: &mut Context<Self>) {
        let close = format!(r#"{{"c":"menuaction","op":"close","id":{id}}}"#);
        self.fileops_send(side, close, cx);
    }

    fn fileops_copy_other_refused(&mut self, side: usize, reply: &Reply, cx: &mut Context<Self>) {
        self.close_copy_other_snapshot(side, reply.id, cx);
        let text = if reply.error.is_empty() {
            self.locale.catalog.tr("jobs.delete.failed")
        } else {
            reply.error.clone()
        };
        self.fileops_say(side, &text, true, cx);
    }
}

#[cfg(test)]
#[path = "fileops_copy_other_tests.rs"]
mod tests;
