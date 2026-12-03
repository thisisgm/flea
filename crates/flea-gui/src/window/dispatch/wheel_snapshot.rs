//! Watch-gate locking and backend snapshot/validation coordination for the action wheel.
use crate::{
    backend::Event as BackendEvent,
    g2::{action_wheel::model::WheelCapture, context_menus::join::identity},
    navigation::watch::Gate,
    state::Shell,
};
use flea::{
    jsondoc::{self, Json},
    ui_logic_status_feedback::status::Hint,
};
use gpui::{Context, Window};

const S_IFREG: u32 = 0o100000;

pub(super) fn snapshot_request(capture: &WheelCapture) -> String {
    let rows = capture
        .rows
        .iter()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r#"{{"c":"menuaction","op":"snapshot","id":{},"listing":{},"rows":[{rows}],"cursor":{}}}"#,
        capture.id, capture.listing, capture.cursor
    )
}

fn str_list(reply: &Json, key: &str) -> Option<Vec<String>> {
    reply.get(key).and_then(Json::as_array).map(|items| {
        items
            .iter()
            .filter_map(Json::as_str)
            .map(str::to_owned)
            .collect()
    })
}

impl Shell {
    pub(crate) fn wheel_event(
        &mut self,
        side: usize,
        event: &BackendEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.wheel_convert_event(side, event, window, cx)
            || self.wheel_menu_event(side, event, window, cx)
    }

    pub(crate) fn set_wheel_gate(
        &mut self,
        side: usize,
        wheel_open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(host) = &self.panes[side] {
            if host.nav.gate.wheel_open != wheel_open {
                let gate = Gate {
                    wheel_open,
                    ..host.nav.gate
                };
                self.set_gate(side, gate, window, cx);
            }
        }
    }

    pub(crate) fn close_wheel_snapshot(&mut self, side: usize, id: u64, cx: &mut Context<Self>) {
        if id > 0 {
            self.menu_send(
                side,
                format!(r#"{{"c":"menuaction","op":"close","id":{id}}}"#),
                cx,
            );
        }
    }

    pub(crate) fn wheel_refuse(
        &mut self,
        side: usize,
        detail: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self
            .action_wheel
            .as_mut()
            .and_then(|wheel| {
                wheel.close();
                wheel.pending = None;
                wheel.capture.as_ref().map(|c| c.id)
            })
            .unwrap_or(0);
        self.close_wheel_snapshot(side, id, cx);
        self.set_wheel_gate(side, false, window, cx);
        let sentence = match detail.filter(|d| !d.is_empty()) {
            Some(d) => format!("{} {d}", self.locale.catalog.tr("menu.refusal.moved")),
            None => self.locale.catalog.tr("menu.refusal.moved"),
        };
        if let Some(host) = self.panes[side].as_mut() {
            host.status = sentence.clone().into();
        }
        self.status_messages(cx, |messages, now| {
            messages.say(&sentence, false, "", Hint::None, now)
        });
        cx.notify();
    }

    pub(crate) fn wheel_identity_matches(&self, side: usize, capture: &WheelCapture) -> bool {
        self.panes[side].as_ref().is_some_and(|host| {
            host.pane.held.listing == capture.listing
                && identity(host, side, false) == capture.identity
        })
    }

    pub(crate) fn wheel_menu_event(
        &mut self,
        side: usize,
        event: &BackendEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if matches!(event, BackendEvent::Drained | BackendEvent::Failed(_)) {
            if self
                .action_wheel
                .as_ref()
                .is_some_and(|w| w.side == side && (w.opened || w.pending.is_some()))
            {
                let _ = self.close_action_wheel(window, cx);
            }
            return false;
        }
        let (BackendEvent::Producer(line) | BackendEvent::Operations(line)) = event else {
            return false;
        };
        let Ok(reply) = jsondoc::parse(line) else {
            return false;
        };
        if reply.get("t").and_then(Json::as_str) != Some("menuaction") {
            return false;
        }
        let id = flea::json::field_usize(line, "id").unwrap_or(0) as u64;
        let Some(capture) = self
            .action_wheel
            .as_ref()
            .and_then(|w| w.capture.clone())
            .filter(|c| c.id == id && c.side == side)
        else {
            return false;
        };
        let op = reply.get("op").and_then(Json::as_str).unwrap_or("");
        if !matches!(op, "snapshot" | "validate" | "close") {
            return false;
        }
        if op == "close" {
            return true;
        }
        if !self.wheel_identity_matches(side, &capture) {
            self.wheel_refuse(side, None, window, cx);
            return true;
        }
        let ok = reply.get("ok").and_then(Json::as_bool) == Some(true);
        let detail = reply
            .get("error")
            .and_then(Json::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        match op {
            "snapshot" => {
                if !ok {
                    if let Some(c) = self.action_wheel.as_mut().and_then(|w| w.capture.as_mut()) {
                        c.failed = true;
                    }
                    self.wheel_refuse(side, detail, window, cx);
                    return true;
                }
                let names = str_list(&reply, "names");
                let single_regular = reply
                    .get("kinds")
                    .and_then(Json::as_array)
                    .is_some_and(|k| {
                        k.len() == 1
                            && matches!(&k[0], Json::Num(n) if n.parse::<u32>() == Ok(S_IFREG))
                    });
                let start_validate = if let Some(wheel) = self.action_wheel.as_mut() {
                    wheel.apply_snapshot(names, single_regular);
                    wheel
                        .pending
                        .as_ref()
                        .is_some_and(|p| p.capture_id == id && !p.validating)
                } else {
                    false
                };
                if start_validate {
                    self.send_wheel_validate(side, window, cx);
                }
                cx.notify();
                true
            }
            "validate" => {
                let waiting = self
                    .action_wheel
                    .as_ref()
                    .and_then(|w| w.pending.as_ref())
                    .is_some_and(|p| p.capture_id == id && p.validating);
                if !waiting {
                    return true;
                }
                if !ok {
                    self.wheel_refuse(side, detail, window, cx);
                    return true;
                }
                let paths = str_list(&reply, "paths").unwrap_or_default();
                let Some(pending) = self.action_wheel.as_mut().and_then(|w| w.pending.take())
                else {
                    return true;
                };
                self.close_wheel_snapshot(side, id, cx);
                self.set_wheel_gate(side, false, window, cx);
                self.execute_wheel_choice(side, pending.choice, paths, capture.path, window, cx);
                cx.notify();
                true
            }
            _ => false,
        }
    }
}
