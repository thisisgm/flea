//! Text and source previews (`code`), in the reply shape `src/backend/codereply.rs` writes on Linux.
use super::platform::{Os, Platform};
use super::wire::{number, text};
use crate::json::{escape, write_escaped};
use crate::jsondoc::Json;
use std::borrow::Cow;
use std::fs::File;
use std::io::Read;

const LARGE_BYTES: usize = 2 * 1024 * 1024;
const NUL_WINDOW: usize = 8192;
const MAX_LINES_PER_PAGE: usize = 2000;
const FNV1A_128_OFFSET: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
const FNV1A_128_PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;

fn line_count(data: &[u8]) -> usize {
    data.iter().filter(|&&b| b == b'\n').count()
        + usize::from(!data.is_empty() && !data.ends_with(b"\n"))
}

fn source_revision(source: &[u8]) -> u128 {
    let mut hash = FNV1A_128_OFFSET;
    for byte in source
        .iter()
        .copied()
        .chain((source.len() as u64).to_le_bytes())
    {
        hash = (hash ^ u128::from(byte)).wrapping_mul(FNV1A_128_PRIME);
    }
    hash
}

fn reply_json(
    token: u64,
    slot: &str,
    state: &str,
    first: usize,
    total: usize,
    lines: &[Option<&str>],
    source: Option<&[u8]>,
) -> String {
    let mut out = format!(
        r#"{{"t":"code","token":{token},"slot":"{}","state":"{state}","first":{first},"total":{total}"#,
        escape(slot)
    );
    if let Some(src) = source {
        use std::fmt::Write as _;
        let _ = write!(out, r#","rev":"{:032x}""#, source_revision(src));
    }
    out.push_str(r#","lines":["#);
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        match line {
            None => out.push_str("[]"),
            Some(text) => {
                out.push_str("[0,\"");
                write_escaped(&mut out, text);
                out.push_str("\"]");
            }
        }
    }
    out.push_str("]}");
    out
}

pub fn handle(doc: &Json) -> String {
    let token = number(doc, "token").unwrap_or(0);
    let slot = text(doc, "slot").unwrap_or("column");
    let first = (number(doc, "first").unwrap_or(1) as usize).max(1);
    let count = (number(doc, "count").unwrap_or(120) as usize).clamp(1, MAX_LINES_PER_PAGE);

    let data: Cow<'_, [u8]> = if let Some(inline) = text(doc, "text") {
        Cow::Borrowed(inline.as_bytes())
    } else if let Some(path_str) = text(doc, "path") {
        let Some(path) = Os::to_native(path_str) else {
            return reply_json(token, slot, "failed", first, 0, &[], None);
        };
        let Ok(meta) = std::fs::metadata(&path) else {
            return reply_json(token, slot, "failed", first, 0, &[], None);
        };
        if !meta.is_file() {
            return reply_json(token, slot, "failed", first, 0, &[], None);
        }
        if meta.len() > LARGE_BYTES as u64 {
            return reply_json(token, slot, "large", first, 0, &[], None);
        }
        let Ok(file) = File::open(&path) else {
            return reply_json(token, slot, "failed", first, 0, &[], None);
        };
        let mut buf = Vec::with_capacity((meta.len() as usize).min(64 * 1024));
        if file
            .take(LARGE_BYTES as u64 + 1)
            .read_to_end(&mut buf)
            .is_err()
        {
            return reply_json(token, slot, "failed", first, 0, &[], None);
        }
        if buf.len() > LARGE_BYTES {
            return reply_json(token, slot, "large", first, 0, &[], None);
        }
        Cow::Owned(crate::textdecode::into_utf8(buf))
    } else {
        return reply_json(token, slot, "failed", first, 0, &[], None);
    };

    if data.len() > LARGE_BYTES {
        return reply_json(token, slot, "large", first, 0, &[], None);
    }
    if data[..data.len().min(NUL_WINDOW)].contains(&0) {
        return reply_json(token, slot, "binary", first, 0, &[], None);
    }

    let total = line_count(&data);
    let body = data.strip_suffix(b"\n").unwrap_or(&data);
    let mut lines: Vec<Option<Cow<'_, str>>> = Vec::new();
    if !data.is_empty() {
        for raw_line in body.split(|&b| b == b'\n').skip(first - 1).take(count) {
            let clean = raw_line.strip_suffix(b"\r").unwrap_or(raw_line);
            if clean.is_empty() {
                lines.push(None);
            } else {
                lines.push(Some(String::from_utf8_lossy(clean)));
            }
        }
    }
    let refs: Vec<Option<&str>> = lines.iter().map(|line| line.as_deref()).collect();
    reply_json(token, slot, "plain", first, total, &refs, Some(&data))
}
