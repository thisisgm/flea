//! Backend replies and cancellation for the LocalSend card.
use crate::state::Shell;
use flea::{jsondoc::Json, ui_logic_send_share::localsend};
use gpui::{Context, Window};

impl Shell {
    /// End the backend job that carries the transfer, the same line the Jobs card's Cancel writes.
    pub(super) fn localsend_cancel(&mut self, job: u64, cx: &mut Context<Self>) {
        let side = self.menu.providers.localsend.model.side;
        self.menu_send(
            side,
            format!(r#"{{"c":"jobs","op":"cancel","id":{job}}}"#),
            cx,
        );
    }

    /// Cancel may be pressed before roots names the job. Keep the request on its pane's sender;
    /// the matching roots reply below turns it into the same Jobs cancel operation.
    pub(super) fn localsend_cancel_request(&mut self, request: u64) {
        let side = self.menu.providers.localsend.model.side;
        self.menu.providers.sides[side].mark_card_cancel(request);
    }

    /// A LocalSend line landed: the look's answer, the job behind our send, or the transfer's verdict.
    pub(crate) fn localsend_reply(
        &mut self,
        side: usize,
        id: u64,
        reply: &Json,
        discovery_finished: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kind = reply.get("t").and_then(Json::as_str).unwrap_or("");
        // The card may already be closed. A pending cancel belongs to the pane's request, not to
        // the card's reset model, so roots can still finish the cancellation after dismissal.
        let pending_cancel = kind == "roots"
            && reply.get("job").and_then(Json::as_bool) == Some(true)
            && number(reply, "requestId")
                .is_some_and(|request| self.menu.providers.sides[side].take_card_cancel(request));
        if pending_cancel {
            self.menu_send(
                side,
                format!(r#"{{"c":"jobs","op":"cancel","id":{id}}}"#),
                cx,
            );
            return;
        }

        let (side_of_card, request) = (
            self.menu.providers.localsend.model.side,
            self.menu.providers.localsend.model.request,
        );
        if !self.localsend_showing() || side_of_card != side {
            return;
        }
        match kind {
            "localsendpeers" => {
                self.localsend_sync(cx);
                if discovery_finished {
                    self.localsend_breathe(window, cx);
                }
            }
            // The job's roots line names the request it carries, which is how Escape can end it.
            "roots"
                if request != 0
                    && reply.get("job").and_then(Json::as_bool) == Some(true)
                    && number(reply, "requestId") == Some(request) =>
            {
                self.menu.providers.localsend.model.bind_job(request, id);
            }
            "localsendsent" if request != 0 && id == request => {
                let ok = reply.get("ok").and_then(Json::as_bool) == Some(true);
                let reason = reply
                    .get("reason")
                    .and_then(Json::as_str)
                    .unwrap_or_default();
                let note = localsend::verdict(&self.locale.catalog, false, reason);
                let effects = self.menu.providers.localsend.model.verdict(ok, note);
                self.localsend_effects(effects, window, cx);
            }
            _ => {}
        }
    }
}

/// A count a reply carries, which jsondoc hands back as the text of its number.
fn number(reply: &Json, key: &str) -> Option<u64> {
    reply
        .get(key)
        .and_then(Json::as_f64)
        .map(|value| value as u64)
}
