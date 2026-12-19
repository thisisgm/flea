//! Receive events and per-request NDJSON approvals.
use super::airdrop::{self, event, failure, field};
use crate::i18n::I18n;
use crate::jsondoc::Json;
use std::io::{Read, Write};
use std::process::{Command, Stdio};

pub const ASK_SECS: u64 = 12;
const RECEIVED: &str = "send.providers.airdrop_received";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Request {
    pub sender: String,
    pub files: Vec<String>,
}

fn strings(doc: &Json, key: &str) -> Vec<String> {
    doc.get(key)
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
        .filter_map(Json::as_str)
        .map(String::from)
        .collect()
}

pub fn serve(
    stdout: impl Read,
    mut stdin: impl Write,
    mut answer: impl FnMut(&Request) -> bool,
    mut heard: impl FnMut(String),
) {
    airdrop::lines(stdout, airdrop::EVENT_LIMIT, |line| {
        if let Some(doc) = event(line, "request") {
            let Some(id) = doc
                .get("id")
                .and_then(Json::as_f64)
                .filter(|n| *n >= 0.0 && *n <= 9_007_199_254_740_991.0 && n.fract() == 0.0)
            else {
                return;
            };
            let request = Request {
                sender: field(&doc, "sender").into(),
                files: strings(&doc, "items"),
            };
            let accept = answer(&request);
            let _ = writeln!(stdin, r#"{{"id":{},"accept":{accept}}}"#, id as u64)
                .and_then(|()| stdin.flush());
        } else {
            heard(line.to_string());
        }
    });
}

// What the receiver said after an Accept: a saved file by its name, a link's text, or why the transfer stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    File(String),
    Link(String),
    Failed(String),
    Withdrawn,
}

pub fn heard(line: &str) -> Vec<Heard> {
    if let Some(doc) = event(line, "received") {
        return strings(&doc, "paths")
            .into_iter()
            .filter_map(|path| {
                let name = path.strip_prefix('/')?.rsplit('/').next()?;
                (!name.is_empty()).then(|| Heard::File(name.into()))
            })
            .collect();
    }
    if let Some(doc) = event(line, "urls") {
        return strings(&doc, "urls").into_iter().map(Heard::Link).collect();
    }
    if let Some((_, why)) = failure(line) {
        return vec![Heard::Failed(why)];
    }
    if event(line, "withdrawn").is_some() {
        return vec![Heard::Withdrawn];
    }
    Vec::new()
}

// The footer's sentence and whether it is an error; `count` files of one transfer are counted after the first.
pub fn heard_said(i18n: &I18n, heard: &Heard, count: usize) -> (String, bool) {
    match heard {
        Heard::File(name) if count == 1 => (i18n.tr_args(RECEIVED, &[name]), false),
        Heard::File(_) => {
            let what = i18n.trn("items.count", count as i64);
            (i18n.tr_args(RECEIVED, &[&what]), false)
        }
        Heard::Link(link) => (i18n.tr_args(RECEIVED, &[link]), false),
        Heard::Failed(reason) if !reason.is_empty() => (
            i18n.tr_args("send.providers.airdrop_reason", &[reason]),
            true,
        ),
        Heard::Failed(_) | Heard::Withdrawn => (i18n.tr("send.providers.airdrop_unfinished"), true),
    }
}

// The body is notification markup, so the sender's and the files' own text is escaped.
fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

// Who is sending and what: one file by name, several counted.
pub fn ask_body(i18n: &I18n, request: &Request) -> String {
    let who = match request.sender.as_str() {
        "" => i18n.tr("send.providers.airdrop_someone"),
        name => escaped(name),
    };
    let what = match request.files.as_slice() {
        [only] => escaped(only),
        files => i18n.trn("items.count", files.len() as i64),
    };
    i18n.tr_args("send.providers.airdrop_asks", &[&who, &what])
}

// Accept and Decline as the notification's actions; notify-send prints its id at once, then the chosen one's name.
pub fn ask_argv(body: &str, accept: &str, decline: &str) -> Vec<String> {
    vec![
        "timeout".into(),
        ASK_SECS.to_string(),
        "notify-send".into(),
        "--app-name=Flea".into(),
        "--print-id".into(),
        format!("--expire-time={}", ASK_SECS * 1000),
        format!("--action=accept={accept}"),
        format!("--action=decline={decline}"),
        "--".into(),
        "AirDrop".into(),
        body.into(),
    ]
}

// The close runs before the receiver gets the answer, so it is bounded too.
pub const CLOSE_SECS: u64 = 1;

// Sample output: `42\naccept\n`, the notification's id and then the action, which is absent when the ask timed out.
pub fn asked(stdout: &str) -> (Option<u32>, bool) {
    let mut lines = stdout.lines().map(str::trim);
    let id = lines.next().and_then(|id| id.parse().ok());
    (id, id.is_some() && lines.next() == Some("accept"))
}

// The notification spec's own close by id; it touches no other sender's notification.
pub fn close_argv(id: u32) -> Vec<String> {
    vec![
        "gdbus".into(),
        "call".into(),
        "--session".into(),
        format!("--timeout={CLOSE_SECS}"),
        "--dest=org.freedesktop.Notifications".into(),
        "--object-path=/org/freedesktop/Notifications".into(),
        "--method=org.freedesktop.Notifications.CloseNotification".into(),
        id.to_string(),
    ]
}

// Only the user's Accept accepts; Decline, a dismissed or expired notification, or no notify-send declines.
pub fn ask(i18n: &I18n, request: &Request) -> bool {
    let argv = ask_argv(
        &ask_body(i18n, request),
        &i18n.tr("send.providers.airdrop_accept"),
        &i18n.tr("send.providers.airdrop_decline"),
    );
    let Ok(mut child) = Command::new(&argv[0])
        .args(&argv[1..])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
    else {
        return false;
    };
    let mut shown = String::new();
    if let Some(stdout) = child.stdout.take() {
        airdrop::lines(stdout, 128, |line| {
            if shown.len() < 128 {
                shown.push_str(line);
                shown.push('\n');
            }
        });
    }
    let _ = child.wait();
    let (id, accepted) = asked(&shown);
    // An answered or expired ask is withdrawn so it never lingers; a failed close leaves only the card's own 12 s.
    if let Some(close) = id.map(close_argv) {
        let _ = Command::new(&close[0])
            .args(&close[1..])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    accepted
}

#[cfg(test)]
#[path = "airdrop_ask_tests.rs"]
mod tests;
