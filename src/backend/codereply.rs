use super::cache::{self, CodeCache, Look};
use super::codeargv::{self, colour_argv, json_argv};
use super::{csvrange, Ask, Source, Ticket, LARGE_BYTES, LONG_LINE, NUL_WINDOW};
use crate::backend::jail;
use crate::backend::regfile::open_regular;
use crate::backend::sgr::{self, Line};
use crate::json::escape;
use std::borrow::Cow;
use std::io::{Read, Write};
use std::process::Stdio;
use std::sync::Arc;

const FNV1A_128_OFFSET: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
const FNV1A_128_PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;
// Margin above CACHE_BYTES for the formatted JSON line-count header before bat's bytes.
const HEADER_SLOP: usize = 64;

#[cfg(test)]
thread_local! { static JAIL_STARTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
#[cfg(test)]
pub(super) fn reset_jail_starts() { JAIL_STARTS.with(|count| count.set(0)); }
#[cfg(test)]
pub(super) fn jail_starts() -> usize { JAIL_STARTS.with(std::cell::Cell::get) }

// None means a newer request took the slot while this one ran.
pub(super) fn answer(ask: &Ask, bat: Option<&str>, ticket: &Ticket) -> Option<String> {
    answer_in(ask, bat, ticket, cache::global())
}

pub(super) fn answer_in(ask: &Ask, bat: Option<&str>, ticket: &Ticket, store: &CodeCache) -> Option<String> {
    if ticket.superseded() { return None; }
    let turn = store.start(&ask.source);
    let Some(end) = ask.end() else {
        return Some(reply(ask, "failed", 0, &[]));
    };
    let range = format!("{}:{end}", ask.first);
    let Some(data) = load(&ask.source) else {
        return Some(reply(ask, "failed", 0, &[]));
    };
    let formatted = takes_jq(&ask.source, &data);
    let verdict = judge(&data, formatted);
    match verdict {
        Verdict::Large => return Some(reply(ask, "large", 0, &[])),
        Verdict::Binary => return Some(reply(ask, "binary", 0, &[])),
        _ => {}
    }
    let Some(bat) = bat.filter(|_| !ask.raw && verdict == Verdict::Styled) else {
        return Some(plain(ask, &data));
    };
    let rev = source_revision(&data);
    // Literal ESC bytes alter bat's line-range output relative to a prefix slice, so skip caching them.
    let mode = if data.contains(&0x1b) { Look::Bounded { remember: false } } else { store.lookup(&turn, rev, ask.first, end) };
    let line = match mode {
        Look::Hit(prefix) => styled_rev(ask, prefix.total, &data, rev, &prefix.window(ask.first, ask.count)),
        Look::Prefix { target, known_total } => {
            let limit = if formatted { known_total } else { Some(line_count(&data).max(1)) };
            let target = limit.map_or(target, |max| target.min(max).max(1));
            let prefix_range = format!("1:{target}");
            match colour(ask, &data, (bat, &prefix_range), formatted, ticket, true)? {
                Colour::Raw { total, raw } => {
                    let complete = target >= total.unwrap_or_else(|| line_count(&data));
                    let prefix = Arc::new(cache::Prefix::new(raw, target, complete, total));
                    let lines = prefix.window(ask.first, ask.count);
                    if ticket.superseded() { return None; }
                    store.install(&turn, rev, prefix);
                    styled_rev(ask, total, &data, rev, &lines)
                }
                Colour::TooLarge => {
                    if ticket.superseded() { return None; }
                    store.mark_capped(&turn, rev);
                    bounded(ask, &data, (bat, &range), formatted, ticket, rev, None)?
                }
                Colour::Plain => plain(ask, &data),
                Colour::Failed => reply(ask, "failed", 0, &[]),
                Colour::Lines { total, lines } => styled_rev(ask, total, &data, rev, &lines),
            }
        }
        Look::Bounded { remember } => bounded(ask, &data, (bat, &range), formatted, ticket, rev, remember.then_some((store, &turn)))?,
    };
    Some(line)
}

fn bounded(ask: &Ask, data: &[u8], run: (&str, &str), formatted: bool, ticket: &Ticket, rev: u128, slot: Option<(&CodeCache, &cache::Turn)>) -> Option<String> {
    Some(match colour(ask, data, run, formatted, ticket, false)? {
        Colour::Lines { total, lines } => {
            if let Some((store, turn)) = slot && !ticket.superseded() { store.remember(turn, rev); }
            styled_rev(ask, total, data, rev, &lines)
        }
        Colour::Raw { total, raw } => styled_rev(ask, total, data, rev, &sgr::parse(&raw)),
        Colour::TooLarge | Colour::Failed => reply(ask, "failed", 0, &[]),
        Colour::Plain => plain(ask, data),
    })
}

#[derive(Debug, PartialEq)]
pub(super) enum Verdict {
    Large,
    Binary,
    Plain,
    Styled,
}

// A long line stays eligible for styling when jq can split it into formatted lines.
pub(super) fn judge(data: &[u8], formatted: bool) -> Verdict {
    if data.len() > LARGE_BYTES {
        Verdict::Large
    } else if data[..data.len().min(NUL_WINDOW)].contains(&0) {
        Verdict::Binary
    } else if !formatted
        && data
            .split(|&b| b == b'\n')
            .any(|line| line.len() > LONG_LINE)
    {
        Verdict::Plain
    } else {
        Verdict::Styled
    }
}

// At most one byte past the large mark of a file is read, as its characters (Latin-1, UTF-16, no byte order mark) unless past the mark, so a decode that shrinks it never hides a large file; a file that cannot be read has no answer.
pub(super) fn load(source: &Source) -> Option<Cow<'_, [u8]>> {
    match source {
        Source::Text { text, .. } => Some(Cow::Borrowed(text.as_bytes())),
        Source::File(path) if flea::bytename::view(path).is_absolute() => {
            let mut data = Vec::new();
            open_regular(&flea::bytename::view(path))?
                .take(LARGE_BYTES as u64 + 1)
                .read_to_end(&mut data)
                .ok()?;
            Some(Cow::Owned(if data.len() > LARGE_BYTES {
                data
            } else {
                flea::textdecode::into_utf8(data)
            }))
        }
        Source::File(_) => None,
    }
}

// The same count src/backend/linecount.rs makes: newlines, plus one for bytes after the last; an empty file has none.
fn line_count(data: &[u8]) -> usize {
    data.iter().filter(|&&b| b == b'\n').count()
        + usize::from(!data.is_empty() && !data.ends_with(b"\n"))
}

// A file whose name ends .json and holds one line is minified, so jq formats it before bat colours it.
pub(super) fn takes_jq(source: &Source, data: &[u8]) -> bool {
    matches!(source, Source::File(path) if is_json(path)) && line_count(data) == 1
}

pub(super) fn is_json(path: &str) -> bool {
    let shown = flea::bytename::display(path);
    let bytes = shown.as_bytes();
    bytes.len() >= 5 && bytes[bytes.len() - 5..].eq_ignore_ascii_case(b".json")
}

pub(super) fn plain(ask: &Ask, data: &[u8]) -> String {
    if let Some(delim) = ask.csv {
        let range = csvrange::align(data, ask.first, ask.count, delim, ask.record);
        let mut out = reply_at(
            ask,
            "plain",
            range.first,
            range.total,
            &plain_lines(data, range.first, range.count),
            Some(data),
        );
        out.insert_str(
            out.len() - 1,
            &format!(
                r#","records":{},"firstRecord":{}"#,
                range.records, range.first_record
            ),
        );
        return out;
    }
    reply_at(
        ask,
        "plain",
        ask.first,
        line_count(data),
        &plain_lines(data, ask.first, ask.count),
        Some(data),
    )
}

// The asked lines as they are, one foreground run each; a blank line has no run.
fn plain_lines(data: &[u8], first: usize, count: usize) -> Vec<Line> {
    if data.is_empty() {
        return Vec::new();
    }
    let body = data.strip_suffix(b"\n").unwrap_or(data);
    body.split(|&b| b == b'\n')
        .skip(first - 1)
        .take(count)
        .map(|line| {
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            if line.is_empty() {
                Vec::new()
            } else {
                vec![(0, String::from_utf8_lossy(line).into_owned())]
            }
        })
        .collect()
}

enum Colour {
    // total is the formatted text's line count when jq made the text, and None when the data's own count stands.
    Lines { total: Option<usize>, lines: Vec<Line> },
    Raw { total: Option<usize>, raw: Vec<u8> },
    TooLarge,
    Plain,
    Failed,
}

// Runs bat (and jq for a one-line .json file) in one jail on the bytes the verdict was made on, which the jail gets on stdin and never opens the file; None when a newer request ended the job.
fn colour(
    ask: &Ask,
    data: &[u8],
    (bat, range): (&str, &str),
    formatted: bool,
    ticket: &Ticket,
    keep_raw: bool,
) -> Option<Colour> {
    if ticket.superseded() {
        return None;
    }
    let json = formatted.then(|| json_argv(bat, range)).flatten();
    let (inner, formatted) = colour_argv(&ask.source, bat, range, json);
    let full = codeargv::jail_argv(&inner);
    #[cfg(test)]
    JAIL_STARTS.with(|count| count.set(count.get() + 1));
    let spawned = jail::spawn_jailed(&full, |cmd| {
        cmd.env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default());
        cmd.env(
            "LANG",
            std::env::var_os("LANG").unwrap_or_else(|| "C.UTF-8".into()),
        );
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
    });
    let Ok(mut jailed) = spawned else {
        return Some(Colour::Failed);
    };
    let (stdin, stdout) = (jailed.child.stdin.take(), jailed.child.stdout.take());
    if !ticket.attach(jailed) {
        return None;
    }
    // Written beside the read: bat may print before it has taken all of its input.
    if let Some(mut stdin) = stdin {
        let bytes = data.to_vec();
        std::thread::spawn(move || {
            let _ = stdin.write_all(&bytes);
        });
    }
    let mut out = Vec::new();
    let limit = keep_raw.then_some(cache::CACHE_BYTES + if formatted { HEADER_SLOP } else { 1 });
    if let Some(mut pipe) = stdout {
        let _ = match limit {
            Some(cap) => pipe.by_ref().take(cap as u64).read_to_end(&mut out),
            None => pipe.read_to_end(&mut out),
        };
    }
    if limit.is_some_and(|cap| out.len() >= cap) {
        return ticket.abort_jail().then_some(Colour::TooLarge);
    }
    let Ok(status) = ticket.reap()? else {
        return Some(Colour::Failed);
    };
    match status.code() {
        Some(0) => {}
        // bat exits 1 on a language it does not know, and that text is shown as it is.
        Some(1) if matches!(&ask.source, Source::Text { lang, .. } if !lang.is_empty()) => {
            return Some(Colour::Plain)
        }
        _ => return Some(Colour::Failed),
    }
    if !formatted {
        return Some(if keep_raw { Colour::Raw { total: None, raw: out } } else { Colour::Lines { total: None, lines: sgr::parse(&out) } });
    }
    // The script's first line is the formatted line count, or x when jq refused the file and bat coloured it as it is.
    let Some(split) = out.iter().position(|&b| b == b'\n') else {
        return Some(Colour::Failed);
    };
    let total = match std::str::from_utf8(&out[..split]).map(str::trim) {
        Ok("x") => None,
        Ok(count) => Some(match count.parse() { Ok(total) => total, Err(_) => return Some(Colour::Failed) }),
        Err(_) => return Some(Colour::Failed),
    };
    Some(if keep_raw { Colour::Raw { total, raw: out.split_off(split + 1) } } else { Colour::Lines { total, lines: sgr::parse(&out[split + 1..]) } })
}

#[cfg(test)]
fn styled(ask: &Ask, formatted: Option<usize>, source: &[u8], lines: &[Line]) -> String {
    styled_rev(ask, formatted, source, source_revision(source), lines)
}

fn styled_rev(ask: &Ask, formatted: Option<usize>, source: &[u8], rev: u128, lines: &[Line]) -> String {
    let total = formatted.unwrap_or_else(|| line_count(source));
    let mut answer = reply_rev(ask, "styled", ask.first, total, lines, Some(rev));
    if formatted.is_some() {
        answer.insert_str(answer.len() - 1, r#","formatted":true"#);
    }
    answer
}

// Sample output: {"t":"code","token":4,"slot":"look","state":"styled","first":1,"total":2,"lines":[[5,"fn",0," main"],[]]}
pub(super) fn reply(ask: &Ask, state: &str, total: usize, lines: &[Line]) -> String {
    reply_at(ask, state, ask.first, total, lines, None)
}

// FNV-1a 128 over the bytes rendered by the backend and their length.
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

fn reply_at(ask: &Ask, state: &str, first: usize, total: usize, lines: &[Line], source: Option<&[u8]>) -> String {
    reply_rev(ask, state, first, total, lines, source.map(source_revision))
}

fn reply_rev(ask: &Ask, state: &str, first: usize, total: usize, lines: &[Line], rev: Option<u128>) -> String {
    let mut out = format!(
        r#"{{"t":"code","token":{},"slot":"{}","state":"{}","first":{},"total":{}"#,
        ask.token,
        escape(&ask.slot),
        state,
        first,
        total
    );
    if let Some(rev) = rev {
        use std::fmt::Write as _;
        let _ = write!(out, r#","rev":"{:032x}""#, rev);
    }
    out.push_str(r#","lines":["#);
    for (i, line) in lines.iter().enumerate() {
        out.push_str(if i == 0 { "[" } else { ",[" });
        for (j, (role, text)) in line.iter().enumerate() {
            out.push_str(if j == 0 { "" } else { "," });
            out.push((b'0' + role) as char);
            out.push_str(",\"");
            out.push_str(&escape(text));
            out.push('"');
        }
        out.push(']');
    }
    out.push(']');
    out.push('}');
    out
}

#[cfg(test)]
#[test]
fn r2_styled_code_reply_marks_only_formatter_output() {
    let ask = Ask::parse(r#"{"path":"/example.json"}"#);
    let raw = b"{}";
    assert!(!styled(&ask, None, raw, &[]).contains(r#""formatted""#));
    let formatted = styled(&ask, Some(1), raw, &[]);
    assert!(formatted.contains(r#""state":"styled""#));
    assert!(formatted.contains(r#""formatted":true"#));
}

#[test]
fn code_replies_share_a_revision_for_the_same_source_bytes() {
    let ask = Ask::parse(r#"{"path":"/example.json"}"#);
    let revision = |answer: String| {
        let doc = flea::jsondoc::parse(&answer).unwrap();
        let rev = doc
            .get("rev")
            .and_then(flea::jsondoc::Json::as_str)
            .unwrap();
        assert_eq!(rev.len(), 32);
        assert!(rev
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
        rev.to_owned()
    };
    let old = br#"{"one":1,"two":2}"#;
    let new = br#"{"one":9,"two":8}"#;
    let old_rev = revision(styled(&ask, Some(4), old, &[]));
    let new_rev = revision(styled(&ask, Some(4), new, &[]));
    assert_ne!(old_rev, new_rev);
    let old_plain = plain(&ask, old);
    assert!(old_plain.contains(&format!(r#","rev":"{old_rev}","lines":["#)));
    assert_eq!(old_rev, revision(old_plain));
    assert_eq!(new_rev, revision(plain(&ask, new)));
    assert!(!reply(&ask, "failed", 0, &[]).contains(r#""rev""#));
}
