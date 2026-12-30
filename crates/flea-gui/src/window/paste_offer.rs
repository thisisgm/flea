//! A paste keeps where it was made and the clipboard offer that stood then, so a late answer never pastes a newer copy.
use super::{paste_path::say, user_key_goto::Seat};
use crate::{g2::file_clipboard::seams::Captured, path::pasted, state::Shell};
use flea::ui_logic_file_clipboard::PasteAsk;
use gpui::{ClipboardItem, ClipboardReadError, Context, Task, Window};

pub(super) type Read = Task<Result<Option<ClipboardItem>, ClipboardReadError>>;

/// A paste gesture: where it was made, and the clipboard offer that stood then.
pub(crate) struct Armed {
    pub(super) side: usize,
    pub(super) seat: Seat,
    /// The board's revision at the gesture; it moves with every selection the backend reports.
    pub(super) revision: u64,
    /// A plain paste, which may open the path its text names.
    pub(super) text: bool,
    /// The board already knew the offer to be an image.
    pub(super) image: bool,
    /// The offer itself; None only for a key press on files the board already holds, which is answered at once.
    pub(super) read: Option<Read>,
}

impl Shell {
    /// Captures a paste as it is made; None where nothing can be pasted. A `deferred` one is answered after more checks, when the watch may have failed, so it always keeps its offer.
    pub(crate) fn paste_gesture(
        &self,
        side: usize,
        text: bool,
        deferred: bool,
        cx: &mut Context<Self>,
    ) -> Option<Armed> {
        let host = self.panes[side].as_ref()?;
        if host.recent.on || flea::ui_logic_picker_portal::is_recent(host.pane.place()) {
            return None;
        }
        let board = &self.clipboard.board;
        let backend = side as u64;
        let settled = board.watching(backend) && board.reads_now(backend);
        Some(Armed {
            side,
            seat: self.goto_seat(side)?,
            revision: board.revision(),
            text,
            image: settled && board.image_available(),
            // The first read of a new offer answers later, so a synchronous one would miss it.
            read: (deferred || !settled || !board.available())
                .then(|| cx.read_clipboard_async(gpui::ClipboardKind::Standard)),
        })
    }

    /// Every paste replaces the lookup before it; `made` is one captured earlier, when its menu row was chosen.
    pub(crate) fn arm_paste(
        &mut self,
        side: usize,
        text: bool,
        made: Option<Armed>,
        cx: &mut Context<Self>,
    ) {
        let board = &self.clipboard.board;
        // This press is refused as busy, so the paste already waiting keeps its own offer.
        if board.paste_waiting(side as u64) && !board.reads_now(side as u64) {
            return;
        }
        self.user_keys.goto.cancel();
        if let Some(armed) = made.or_else(|| self.paste_gesture(side, text, false, cx)) {
            self.user_keys.goto.arm(armed);
        }
    }

    /// Sends the ask only when it is still about the offer its gesture was made on.
    pub(crate) fn paste_asked(
        &mut self,
        ask: PasteAsk,
        captured: Captured,
        armed: Option<Armed>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A newer action replaced the gesture, so its late answer pastes nothing.
        let Some(armed) = armed else {
            return;
        };
        let side = armed.side;
        let same = self.clipboard.board.revision() == armed.revision;
        let image = matches!(ask, PasteAsk::Image { .. });
        if !self.goto_stands(side, &armed.seat, window, cx) {
            // The pane moved on, so nothing is pasted and nothing is said.
        } else if !image && same && armed.read.is_none() {
            self.send_paste(side, &ask, captured, window, cx);
        } else if image {
            self.look_up_pasted(ask, armed, super::paste_path::is_folder, window, cx);
        } else if same && self.clipboard.board.held_alone() {
            // The system clipboard refused this window's copy, so its own offer cannot name it.
            self.send_paste(side, &ask, captured, window, cx);
        } else {
            self.check_files(ask, captured, armed, window, cx);
        }
    }

    /// Whether the answered paste's gesture still stands; a displaced one says nothing where the user is now.
    pub(crate) fn paste_stands(
        &self,
        armed: Option<&Armed>,
        window: &Window,
        cx: &Context<Self>,
    ) -> bool {
        armed.is_some_and(|armed| self.goto_stands(armed.side, &armed.seat, window, cx))
    }

    // Files read after the gesture, or held from before the watch failed, go only when the gesture's own offer names the same ones.
    fn check_files(
        &mut self,
        ask: PasteAsk,
        captured: Captured,
        mut armed: Armed,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let side = armed.side;
        let task = cx.spawn_in(window, async move |this, cx| {
            let item = match armed.read.take() {
                Some(read) => read.await.ok().flatten(),
                None => None,
            };
            let _ = this.update_in(cx, |shell, window, cx| {
                shell.user_keys.goto.cancel();
                if !shell.goto_stands(side, &armed.seat, window, cx) {
                    return;
                }
                let own = item.as_ref().is_some_and(|item| {
                    pasted::holds(item, &captured.paths, captured.moving, &captured.token)
                });
                let path = armed.text
                    && item
                        .as_ref()
                        .is_some_and(|item| matches!(pasted::offer(item), pasted::Offer::Text(_)));
                if own {
                    shell.send_paste(side, &ask, captured, window, cx);
                } else if path {
                    armed.read = Some(Task::ready(Ok(item)));
                    shell.look_up_pasted(ask, armed, super::paste_path::is_folder, window, cx);
                } else {
                    say(shell, side, "clipboard.reading", cx);
                }
            });
        });
        self.user_keys.goto.deliver(side, task);
    }
}
