//! Direct `convertbatch` dispatch and reply handling for the action wheel's format sub-entries.
use crate::{state::Shell, window::navigate::Step};
use flea::{
    json::escape,
    jsondoc::{self, Json},
    ui_logic_status_feedback::status::Hint,
};
use gpui::{Context, Window};

const WHEEL_ACTIVITY: u64 = (1 << 32) + 1;

#[derive(Clone, Debug)]
pub(crate) struct WheelConvert {
    pub side: usize,
    pub request_id: u64,
    pub operation_id: Option<u64>,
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
        self.wheel_convert = Some(WheelConvert {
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
        let Some(run) = self.wheel_convert.as_ref() else {
            return false;
        };
        if run.side != side {
            return false;
        }
        match event {
            crate::backend::Event::Drained | crate::backend::Event::Failed(_) => {
                self.wheel_convert = None;
                self.status_messages(cx, |messages, now| {
                    messages.set_activity(WHEEL_ACTIVITY, "", 0, false, false, now)
                });
                return false;
            }
            crate::backend::Event::Refused {
                operation, message, ..
            } if operation == "convert" || operation == "convertbatch" => {
                self.wheel_convert = None;
                let err = message.clone();
                self.status_messages(cx, |messages, now| {
                    messages.set_activity(WHEEL_ACTIVITY, "", 0, false, false, now);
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
        if num(&doc, "requestId") != Some(run.request_id) {
            return false;
        }
        let id = num(&doc, "id").unwrap_or(0);
        match kind {
            "convertstarted" => {
                if let Some(run) = self.wheel_convert.as_mut() {
                    run.operation_id = Some(id);
                }
                true
            }
            "convertprogress" => {
                let name = doc.get("name").and_then(Json::as_str).unwrap_or("");
                self.status_messages(cx, |messages, now| {
                    messages.set_activity(WHEEL_ACTIVITY, name, 0, true, false, now)
                });
                cx.notify();
                true
            }
            "convertdone" => {
                self.wheel_convert = None;
                self.status_messages(cx, |messages, now| {
                    messages.set_activity(WHEEL_ACTIVITY, "", 0, false, false, now)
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
