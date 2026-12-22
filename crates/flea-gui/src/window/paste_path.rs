//! A paste that finds no files reads the clipboard's text as one path: a folder opens, and a file or a link opens its folder with that row selected.
use super::{navigate::Step, paste_image::Bound, paste_offer::Armed};
use crate::{navigation::history::parent_of, path::pasted, state::Shell};
use flea::{
    bytename,
    ui_logic_file_clipboard::{PasteAsk, DEST_CHANGED},
    ui_logic_status_feedback::status::Hint,
};
use gpui::{ClipboardReadError, Context, Window};
use std::{io, path::Path, time::Duration};

// Long enough for a sleeping disk to spin up; a dead mount is given up on here.
const LOOKUP_TIMEOUT: Duration = Duration::from_secs(10);
// GPUI reads less than the backend does; the words are the backend's own.
const TOO_LARGE: &str = "the clipboard image is too large to paste";

pub(super) enum Found {
    Image(Bound),
    /// The image could not be read, in the backend's words.
    Unread(String),
    Changed,
    Folder(String),
    File(String),
    Failed(String, io::Error),
    Nothing,
    /// Already said, or no longer wanted.
    Quiet,
}

impl Shell {
    /// Reads an ask the backend's files do not answer from the gesture's own offer, whatever was copied since: its image, or its text as a path.
    pub(super) fn look_up_pasted(
        &mut self,
        ask: PasteAsk,
        armed: Armed,
        probe: impl FnOnce(&Path) -> io::Result<bool> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Armed {
            side,
            seat,
            revision,
            text: plain,
            image,
            read,
        } = armed;
        // An image the backend named since the gesture only words a failed read; nothing is asked of it.
        let board = &self.clipboard.board;
        let named = image || (board.image_available() && board.revision() != revision);
        // A relative path starts where Copy As Relative Path wrote it from, never in a folder opened in place.
        let Some(listed) = self.panes[side].as_ref().map(|host| host.path.clone()) else {
            return;
        };
        let task = cx.spawn_in(window, async move |this, cx| {
            let (item, failed) = match read {
                Some(read) => match read.await {
                    Ok(item) => (item, None),
                    Err(error) => (None, Some(error)),
                },
                None => (None, Some(ClipboardReadError::Cancelled)),
            };
            let offer = item.as_ref().map_or(pasted::Offer::Nothing, pasted::offer);
            let path = match &offer {
                pasted::Offer::Text(text) if plain && !image => {
                    let home = std::env::var("HOME").unwrap_or_default();
                    pasted::target(text, &listed, &home)
                }
                _ => None,
            };
            let found = match path {
                Some(path) => {
                    let target = bytename::exact(&path);
                    let (checked, answer) = async_channel::bounded(1);
                    // A dead mount holds only this worker, never the window.
                    let job = Box::new(move || {
                        if !checked.is_closed() {
                            let _ = checked.try_send(probe(&target));
                        }
                    });
                    let sent = this.update_in(cx, |shell, window, cx| {
                        let stands = shell.goto_stands(side, &seat, window, cx);
                        if !stands {
                            shell.user_keys.goto.cancel();
                        }
                        stands.then(|| shell.user_keys.goto.submit(job))
                    });
                    let checked = match sent {
                        Ok(Some(Ok(()))) => {
                            let timer = cx.background_executor().timer(LOOKUP_TIMEOUT);
                            futures_lite::future::or(
                                async {
                                    let gone = Err(io::ErrorKind::BrokenPipe.into());
                                    answer.recv().await.unwrap_or(gone)
                                },
                                async {
                                    timer.await;
                                    Err(io::ErrorKind::TimedOut.into())
                                },
                            )
                            .await
                        }
                        Ok(Some(Err(error))) => Err(error),
                        // The pane moved on, so nothing is asked and nothing is said.
                        Ok(None) | Err(_) => return,
                    };
                    outcome(path, checked)
                }
                None => match item {
                    Some(item) if offer == pasted::Offer::Image => {
                        let known = image.then_some(revision);
                        super::paste_image::bind(&this, (side, &seat), item, known, cx).await
                    }
                    Some(_) if image => Found::Changed,
                    Some(_) => Found::Nothing,
                    // The backend can only name the image offered by then, so without the gesture's own none is asked for.
                    None if named && failed == Some(ClipboardReadError::TooLarge) => {
                        Found::Unread(TOO_LARGE.to_owned())
                    }
                    // A read cut short by a newer copy has lost the gesture's own offer.
                    None if named || failed == Some(ClipboardReadError::Cancelled) => {
                        Found::Changed
                    }
                    None => Found::Nothing,
                },
            };
            let _ = this.update_in(cx, |shell, window, cx| {
                shell.user_keys.goto.cancel();
                if shell.goto_stands(side, &seat, window, cx) {
                    shell.land_pasted(side, &ask, found, window, cx);
                }
            });
        });
        self.user_keys.goto.deliver(side, task);
    }

    fn land_pasted(
        &mut self,
        side: usize,
        ask: &PasteAsk,
        found: Found,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let unproven = matches!(
            ask,
            PasteAsk::Image {
                path_only: true,
                ..
            }
        );
        match found {
            // The cursor's folder could not be proven, so only a path had leave to open.
            Found::Image(_) if unproven => say(self, side, DEST_CHANGED, cx),
            Found::Image(bound) if self.still_offered(&bound, cx) => {
                self.clipboard_image(side, ask, &bound.hash, cx)
            }
            Found::Image(_) | Found::Changed => say(self, side, "clipboard.reading", cx),
            Found::Unread(message) => self.image_unread(side, &message, cx),
            Found::Quiet => {}
            Found::Folder(path) => {
                let _ = self.step(side, Step::OpenPlace(path), window, cx);
            }
            Found::File(path) => self.reveal_pasted(side, path, window, cx),
            Found::Failed(path, error) => {
                self.goto_io_error(&bytename::display(&path), &error, cx);
            }
            // The image paste reads the clipboard as it is by then, so text never falls through to it.
            Found::Nothing => say(self, side, "menu.refusal.empty_clipboard", cx),
        }
    }

    // Show Original's landing: the folder opens as any other and the file waits for its row.
    fn reveal_pasted(
        &mut self,
        side: usize,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        let name = path.rsplit('/').next().unwrap_or_default();
        let hidden = name.starts_with('.') && !host.nav.folders.borrow().hidden;
        let filtered =
            hidden.then(|| crate::path::Said::Filtered(bytename::display(name).into_owned()));
        let folder = parent_of(&path).to_owned();
        host.nav.pending_select = Some(path);
        let _ = self.step(side, Step::Open(folder), window, cx);
        if let Some(said) = filtered {
            let text = said.text(&self.locale.catalog);
            self.status_messages(cx, |messages, now| {
                messages.say(&text, false, "", Hint::None, now)
            });
        }
    }
}

/// A refusal in the pane and the status line, both in the catalog's words.
pub(super) fn say(shell: &mut Shell, side: usize, key: &str, cx: &mut Context<Shell>) {
    let sentence = shell.locale.catalog.tr(key);
    if let Some(host) = shell.panes[side].as_mut() {
        host.status = sentence.clone().into();
    }
    shell.status_messages(cx, |messages, now| {
        messages.say(&sentence, false, "", Hint::None, now)
    });
    cx.notify();
}

// Only a check that never finished is an error; a path that is not there reads as plain text.
fn outcome(path: String, checked: io::Result<bool>) -> Found {
    match checked {
        Ok(true) => Found::Folder(path),
        Ok(false) => Found::File(path),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
            ) =>
        {
            Found::Failed(path, error)
        }
        Err(_) => Found::Nothing,
    }
}

// The path's own entry, so a link to a folder, and one that leads nowhere, is shown where it lies.
pub(super) fn is_folder(path: &Path) -> io::Result<bool> {
    Ok(std::fs::symlink_metadata(path)?.is_dir())
}

#[cfg(test)]
#[path = "paste_path_tests.rs"]
mod tests;
