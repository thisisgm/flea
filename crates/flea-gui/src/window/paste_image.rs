//! An image paste names the one PNG of its gesture by hash, so the backend, which reads the clipboard again, writes no newer one.
use super::{paste_path::Found, user_key_goto::Seat};
use crate::{path::pasted, state::Shell};
use flea::{
    ui_logic_file_clipboard::image_hash,
    ui_logic_status_feedback::{errors, status::Hint},
};
use gpui::{AsyncWindowContext, ClipboardItem, Context, WeakEntity};

/// The gesture's image by hash, with what must still hold when the paste is sent.
pub(super) struct Bound {
    pub(super) hash: String,
    /// The gesture's own offer, without which no hash is taken for its image.
    item: ClipboardItem,
    /// The board's revision when the backend was asked for the hash; None where the bytes were the offer's own.
    asked: Option<u64>,
}

/// Names the gesture's image from its own bytes. GPUI gives a mixed offer's text only, so there the backend reads the PNG to name it.
pub(super) async fn bind(
    shell: &WeakEntity<Shell>,
    (side, seat): (usize, &Seat),
    item: ClipboardItem,
    known: Option<u64>,
    cx: &mut AsyncWindowContext,
) -> Found {
    if pasted::png(&item).is_some() {
        let named = cx.background_executor().spawn(async move {
            let hash = pasted::png(&item).map(image_hash).unwrap_or_default();
            Bound {
                hash,
                item,
                asked: None,
            }
        });
        return Found::Image(named.await);
    }
    let sent = shell.update_in(cx, |shell, window, cx| {
        let revision = shell.clipboard.board.revision();
        if !shell.goto_stands(side, seat, window, cx) {
            Err(Found::Quiet)
        } else if known.is_some_and(|known| known != revision) || !still_held(&item, cx) {
            Err(Found::Changed)
        } else {
            let answer = shell.ask_image_hash(side, cx).ok_or(Found::Quiet)?;
            Ok((revision, answer))
        }
    });
    let (revision, answer) = match sent {
        Ok(Ok(sent)) => sent,
        Ok(Err(found)) => return found,
        Err(_) => return Found::Quiet,
    };
    match answer.recv().await {
        Ok(Ok(hash)) if hash.is_empty() => Found::Nothing,
        Ok(Ok(hash)) => Found::Image(Bound {
            hash,
            item,
            asked: Some(revision),
        }),
        Ok(Err(message)) => Found::Unread(message),
        // The backend ended before it answered.
        Err(_) => Found::Changed,
    }
}

// The offer itself is compared, since the board's revision stands still once its watch has failed.
fn still_held(own: &ClipboardItem, cx: &Context<Shell>) -> bool {
    cx.read_clipboard(gpui::ClipboardKind::Standard)
        .is_some_and(|now| pasted::same(own, &now))
}

impl Shell {
    /// Whether nothing newer was copied since the gesture, as far as the board and GPUI know.
    pub(super) fn still_offered(&self, bound: &Bound, cx: &Context<Self>) -> bool {
        let revision = self.clipboard.board.revision();
        bound.asked.is_none_or(|asked| asked == revision) && still_held(&bound.item, cx)
    }

    /// The backend's own refusal, worded as it is when the paste itself is refused.
    pub(super) fn image_unread(&mut self, side: usize, message: &str, cx: &mut Context<Self>) {
        let text = errors::sentence("pasteimage", message, "").render(&self.locale.catalog);
        if let Some(host) = self.panes[side].as_mut() {
            host.status = text.clone().into();
        }
        self.status_messages(cx, |messages, now| {
            messages.say(&text, true, "", Hint::None, now)
        });
        cx.notify();
    }
}
