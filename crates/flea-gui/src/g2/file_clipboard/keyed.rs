//! The listing keys the Clipboard answers: its verbs, the folder a paste lands in, Copy path over the pane's targets, and the image a paste of an empty clipboard sends.
use super::join::PaneWire;
use super::seams::{Captured, Wire};
use super::{keys::Verb, Landing};
use crate::state::Shell;
use flea::ui_logic_file_clipboard::{self as core, PasteAsk};
use flea::ui_logic_status_feedback::status::Hint;
use gpui::{Context, Window};

impl Shell {
    /// A key verb: copy, cut, paste, forced move and the link pastes call the Clipboard here, never through an emitted action.
    pub(crate) fn clipboard_action(
        &mut self,
        action: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if action == "carry" {
            return self.carry_lift(window, cx);
        }
        let Some(verb) = Verb::parse(action) else {
            return false;
        };
        let side = self.focus_side;
        if self.panes[side].is_none() {
            return false;
        }
        let (rows, dest) = if matches!(verb, Verb::Copy | Verb::Cut) {
            let Some(rows) = self.pick_rows(side, cx) else {
                return true;
            };
            (rows, None)
        } else {
            let dest = self.cursor_paste_folder(side);
            let Some(dest) = dest.or_else(|| self.path_only_folder(side, action)) else {
                self.paste_waits(side, cx);
                return true;
            };
            self.arm_paste(side, verb == Verb::Paste, None, cx);
            (Vec::new(), Some(dest))
        };
        self.clipboard_run(
            side,
            Box::new(
                move |board, i18n, backend, take, landing, wire, sink, owner| {
                    let landing = Landing {
                        dest: dest.as_ref().map_or(landing.path, |dest| &dest.path),
                        opened: dest.as_ref().and_then(|dest| dest.opened),
                        ..landing
                    };
                    let said = board.act(
                        i18n, backend, verb, None, rows, take, landing, wire, sink, owner,
                    );
                    ((), said.unwrap_or_default())
                },
            ),
            window,
            cx,
        );
        true
    }

    // The cursor row's own rule, as a copy reads its rows: in an outline a cursor still settling names no folder.
    pub(crate) fn cursor_paste_folder(&self, side: usize) -> Option<core::Folder> {
        let host = self.panes[side].as_ref()?;
        if self.outlined(side) && host.row_targets_pending() {
            return None;
        }
        self.paste_folder(side, Some(host.pane.cursor))
    }

    // Empty space and a peeked path keep the folder the menu opened on; a row follows the key's rule.
    pub(super) fn menu_paste_folder(
        &self,
        capture: &crate::g2::context_menus::join::Captured,
        action: &str,
    ) -> Option<core::Folder> {
        let host = self.panes[capture.side].as_ref()?;
        if !matches!(action, "paste" | "pasteAs") || capture.background || capture.external(host) {
            return Some(core::Folder {
                path: capture.path.clone(),
                opened: None,
            });
        }
        let stale = self.outlined(capture.side) && capture.listing != host.pane.held.listing;
        (!stale)
            .then(|| self.paste_folder(capture.side, Some(capture.cursor)))
            .flatten()
            .or_else(|| self.path_only_folder(capture.side, action))
    }

    // Copied text only opens the path it names, so it needs no folder; this one has no identity, and files or an image never land in it.
    fn path_only_folder(&self, side: usize, action: &str) -> Option<core::Folder> {
        let host = self.panes[side].as_ref()?;
        (action == "paste" && self.clipboard.board.text_available()).then(|| core::Folder {
            path: host.path.clone(),
            opened: Some(core::Opened {
                listing: host.pane.held.listing,
                writable: false,
                identity: None,
            }),
        })
    }

    pub(crate) fn paste_waits(&mut self, side: usize, cx: &mut Context<Self>) {
        let text = self.locale.catalog.tr("pane.busy");
        self.fileops_say(side, &text, false, cx);
    }

    /// Runs any Copy As leaf action (copyPath, copyRelative, copyName, copyStem, copyUri, copyQuoted) directly from a listing key.
    pub(crate) fn clipboard_copy_as(
        &mut self,
        action: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
                        action,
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
        let PasteAsk::Image {
            dest, name, held, ..
        } = ask
        else {
            return;
        };
        if self.image_paste_busy(side, cx) {
            return;
        }
        let backend = self.panes[side]
            .as_ref()
            .and_then(|host| host.backend.as_ref());
        if !PaneWire(backend).send(core::paste_image_line(dest, name, *held, hash)) {
            self.say_stopped(cx);
        }
    }
}
