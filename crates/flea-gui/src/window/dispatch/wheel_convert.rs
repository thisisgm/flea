//! Direct `convertbatch` dispatch and reply handling for the action wheel's format sub-entries.
use crate::{state::Shell, window::navigate::Step};
use flea::{
    json::escape,
    jsondoc::{self, Json},
    ui_logic_status_feedback::status::Hint,
};
use gpui::{Context, Window};

const WHEEL_ACTIVITY_BASE: u64 = 1 << 32;

#[derive(Clone, Debug)]
pub(crate) struct WheelConvert {
    pub side: usize,
    pub request_id: u64,
    pub operation_id: Option<u64>,
}

impl WheelConvert {
    fn activity_id(&self) -> u64 {
        WHEEL_ACTIVITY_BASE.wrapping_add(self.request_id)
    }
}

fn num(doc: &Json, key: &str) -> Option<u64> {
    match doc.get(key)? {
        Json::Num(n) => n.parse().ok(),
        _ => None,
    }
}

impl Shell {
    pub(crate) fn start_wheel_convert(
        &mut self,
        side: usize,
        path: String,
        format: &'static str,
        cx: &mut Context<Self>,
    ) {
        self.wheel_convert_serial = self.wheel_convert_serial.wrapping_add(1).max(1);
        let request_id = self.wheel_convert_serial;
        let line = format!(
            r#"{{"c":"convertbatch","requestId":{request_id},"menuId":0,"paths":["{}"],"format":"{}","strip":false,"combine":false,"pages":"All"}}"#,
            escape(&path),
            escape(format),
        );
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        let Some(backend) = host.backend.as_ref() else {
            return;
        };
        if let Err(error) = backend.operation(line) {
            host.record_error(error, &self.locale);
            cx.notify();
            return;
        }
        self.wheel_converts.push(WheelConvert {
            side,
            request_id,
            operation_id: None,
        });
        let text = self.locale.catalog.tr("dialogs.output.converting");
        self.status_messages(cx, |messages, now| {
            messages.say(&text, false, "", Hint::None, now)
        });
        cx.notify();
    }

    pub(crate) fn wheel_convert_event(
        &mut self,
        side: usize,
        event: &crate::backend::Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.wheel_converts.iter().any(|run| run.side == side) {
            return false;
        }
        match event {
            crate::backend::Event::Drained | crate::backend::Event::Failed(_) => {
                let mut cleared = Vec::new();
                self.wheel_converts.retain(|run| {
                    if run.side == side {
                        cleared.push(run.activity_id());
                        false
                    } else {
                        true
                    }
                });
                self.status_messages(cx, |messages, now| {
                    for activity in cleared {
                        messages.set_activity(activity, "", 0, false, false, now);
                    }
                });
                return false;
            }
            crate::backend::Event::Refused {
                operation, message, ..
            } if operation == "convert" || operation == "convertbatch" => {
                let pos = self
                    .wheel_converts
                    .iter()
                    .position(|run| run.side == side && run.operation_id.is_none())
                    .or_else(|| self.wheel_converts.iter().position(|run| run.side == side));
                let Some(pos) = pos else {
                    return false;
                };
                let removed = self.wheel_converts.remove(pos);
                let err = message.clone();
                self.status_messages(cx, |messages, now| {
                    messages.set_activity(removed.activity_id(), "", 0, false, false, now);
                    messages.say(&err, true, "", Hint::None, now)
                });
                cx.notify();
                return true;
            }
            _ => {}
        }
        let crate::backend::Event::Operations(line) = event else {
            return false;
        };
        let Ok(doc) = jsondoc::parse(line) else {
            return false;
        };
        let kind = doc.get("t").and_then(Json::as_str).unwrap_or("");
        let Some(request_id) = num(&doc, "requestId") else {
            return false;
        };
        let Some(idx) = self
            .wheel_converts
            .iter()
            .position(|run| run.side == side && run.request_id == request_id)
        else {
            return false;
        };
        let id = num(&doc, "id").unwrap_or(0);
        let activity = self.wheel_converts[idx].activity_id();
        match kind {
            "convertstarted" => {
                self.wheel_converts[idx].operation_id = Some(id);
                true
            }
            "convertprogress" => {
                let name = doc.get("name").and_then(Json::as_str).unwrap_or("");
                self.status_messages(cx, |messages, now| {
                    messages.set_activity(activity, name, 0, true, false, now)
                });
                cx.notify();
                true
            }
            "convertdone" => {
                self.wheel_converts.remove(idx);
                self.status_messages(cx, |messages, now| {
                    messages.set_activity(activity, "", 0, false, false, now)
                });
                let ok = doc.get("ok").and_then(Json::as_bool) == Some(true);
                let out_path = doc.get("path").and_then(Json::as_str).unwrap_or("");
                let err = doc.get("err").and_then(Json::as_str).unwrap_or("");
                let text = if ok {
                    let leaf = out_path.rsplit('/').next().unwrap_or(out_path);
                    self.locale
                        .catalog
                        .tr_args("dialogs.output.completed", &[leaf])
                } else {
                    self.locale
                        .catalog
                        .tr_args("dialogs.output.error.operation", &[err])
                };
                self.status_messages(cx, |messages, now| {
                    messages.say(&text, !ok, "", Hint::None, now)
                });
                if ok && !out_path.is_empty() {
                    let _ = self.step(side, Step::Refresh(Some(out_path.to_owned())), window, cx);
                }
                cx.notify();
                true
            }
            _ => false,
        }
    }
}
