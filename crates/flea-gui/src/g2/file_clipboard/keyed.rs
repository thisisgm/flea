//! The listing keys the Clipboard answers beside its verbs: Copy path over the pane's targets, and the image a paste of an empty clipboard sends.
use super::join::PaneWire;
use super::seams::{Captured, Wire};
use crate::state::Shell;
use flea::ui_logic_file_clipboard::{self as core, PasteAsk};
use flea::ui_logic_status_feedback::status::Hint;
use gpui::{Context, Window};

impl Shell {
    /// Focus.js copyPath: the Copy As path form over the visible selection, else the visible cursor row, named by the backend as the menu leaf names them.
    pub(crate) fn clipboard_copy_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let side = self.focus_side;
        let Some(rows) = self.pick_rows(side, cx) else {
            return;
        };
        self.clipboard_run(
            side,
            Box::new(
                move |board, i18n, backend, take, landing, wire, sink, owner| {
                    let said = board.menu_action(
                        i18n,
                        backend,
                        "copyPath",
                        &[],
                        "",
                        rows,
                        take,
                        landing,
                        wire,
                        sink,
                        owner,
                    );
                    ((), said)
                },
            ),
            window,
            cx,
        );
    }

    /// Checked files go to the collision host and hold their captured entry.
    pub(crate) fn send_paste(
        &mut self,
        side: usize,
        ask: &PasteAsk,
        captured: Captured,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((request, cut)) = super::join::request(ask) else {
            return;
        };
        if self.ask_operation(side, &request, &[], cut, window, cx) {
            self.clipboard.captured[side] = Some(captured);
        }
    }

    // Image writes do not enter the transfer queue, so a running operation refuses them.
    fn image_paste_busy(&mut self, side: usize, cx: &mut Context<Self>) -> bool {
        let busy = self
            .operation_view(side)
            .is_some_and(|view| view.read(cx).model.wire.transfer.running);
        if busy {
            let sentence = self.locale.catalog.tr("jobs.error.busy");
            if let Some(host) = self.panes[side].as_mut() {
                host.status = sentence.clone().into();
            }
            self.status_messages(cx, |messages, now| {
                messages.say(&sentence, true, "", Hint::None, now)
            });
        }
        busy
    }

    /// Asks the backend to name the PNG offered now; None once a refusal is said.
    pub(crate) fn ask_image_hash(
        &mut self,
        side: usize,
        cx: &mut Context<Self>,
    ) -> Option<async_channel::Receiver<Result<String, String>>> {
        if self.image_paste_busy(side, cx) {
            return None;
        }
        let backend = self.panes[side]
            .as_ref()
            .and_then(|host| host.backend.as_ref());
        let answer = (self.clipboard.board).hash_image(side as u64, &PaneWire(backend));
        if answer.is_none() {
            self.say_stopped(cx);
        }
        answer
    }

    /// Clipboard.js paste: with no paths the backend pastes the clipboard image as a stamped file, outside the collision ask, and only the one this hash names.
    pub(crate) fn clipboard_image(
        &mut self,
        side: usize,
        ask: &PasteAsk,
        hash: &str,
        cx: &mut Context<Self>,
    ) {
        let PasteAsk::Image { dest, name } = ask else {
            return;
        };
        if self.image_paste_busy(side, cx) {
            return;
        }
        let backend = self.panes[side]
            .as_ref()
            .and_then(|host| host.backend.as_ref());
        if !PaneWire(backend).send(core::paste_image_line(dest, name, hash)) {
            self.say_stopped(cx);
        }
    }
}
