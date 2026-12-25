//! Exact JSON wire sizing and batch splitting for `emblems` viewport queries.
use flea::{
    jsondoc::Json,
    plugin_runtime::protocol::MAX_MESSAGE,
    ui_logic_plugin_settings::{emblems::MAX_PATHS, wire},
};
use std::collections::VecDeque;

/// Budget sized so both request and a full two-badge reply fit cleanly inside the 64 KiB wire cap.
const MAX_REPLY_BUDGET_BYTES: usize = 56 * 1024;
const REPLY_ENVELOPE_BYTES: usize = 64;
const PER_PATH_REPLY_OVERHEAD: usize = 36;

/// Exact JSON-quoted byte length produced by `flea::json::write_escaped`.
pub(in super::super) fn json_string_wire_len(s: &str) -> usize {
    let mut len = 2usize;
    for byte in s.bytes() {
        len += match byte {
            b'"' | b'\\' | b'\n' | b'\r' | b'\t' => 2,
            0..0x20 => 6,
            _ => 1,
        };
    }
    len
}

/// Largest quoted length a plugin may answer with: encoders such as Python's write non-ASCII as `\uXXXX`.
pub(in super::super) fn json_reply_string_len(s: &str) -> usize {
    let ascii = json_string_wire_len(s) - s.len();
    s.chars().fold(ascii, |len, c| {
        len + if c.is_ascii() { 1 } else { c.len_utf16() * 6 }
    })
}

fn request_envelope_bytes(plugin_id: &str) -> usize {
    wire::request_line(
        u64::MAX,
        "runtime",
        plugin_id,
        vec![(
            "request",
            Json::Obj(vec![
                ("op".into(), Json::Str("emblems".into())),
                ("paths".into(), Json::Arr(Vec::new())),
            ]),
        )],
    )
    .len()
}

pub(in super::super) fn batch_paths_with_limits(
    paths: &[String],
    req_envelope: usize,
    max_paths: usize,
    max_request_bytes: usize,
    max_reply_bytes: usize,
) -> VecDeque<Vec<String>> {
    let mut batches = VecDeque::new();
    let mut current = Vec::new();
    let mut req_bytes = req_envelope;
    let mut reply_bytes = REPLY_ENVELOPE_BYTES;
    for path in paths {
        let wire_len = json_string_wire_len(path);
        // Skip any single pathological path that alone cannot fit within the wire limit.
        if req_envelope.saturating_add(wire_len) > max_request_bytes {
            continue;
        }
        let req_add = if current.is_empty() {
            wire_len
        } else {
            wire_len.saturating_add(1)
        };
        let reply_add = json_reply_string_len(path).saturating_add(PER_PATH_REPLY_OVERHEAD);
        if !current.is_empty()
            && (current.len() >= max_paths
                || req_bytes.saturating_add(req_add) > max_request_bytes
                || reply_bytes.saturating_add(reply_add) > max_reply_bytes)
        {
            batches.push_back(std::mem::take(&mut current));
            req_bytes = req_envelope;
            reply_bytes = REPLY_ENVELOPE_BYTES;
        }
        let req_add = if current.is_empty() {
            wire_len
        } else {
            wire_len.saturating_add(1)
        };
        req_bytes = req_bytes.saturating_add(req_add);
        reply_bytes = reply_bytes.saturating_add(reply_add);
        current.push(path.clone());
    }
    if !current.is_empty() {
        batches.push_back(current);
    }
    batches
}

pub(super) fn batch_paths(paths: &[String], plugin_id: &str) -> VecDeque<Vec<String>> {
    batch_paths_with_limits(
        paths,
        request_envelope_bytes(plugin_id),
        MAX_PATHS,
        MAX_MESSAGE,
        MAX_REPLY_BUDGET_BYTES,
    )
}
