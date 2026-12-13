use super::codeargv::{self, colour_argv, json_argv};
use super::{csvrange, Ask, Source, Ticket, LARGE_BYTES, LONG_LINE, NUL_WINDOW};
use crate::backend::jail;
use crate::backend::regfile::open_regular;
use crate::backend::sgr::{self, Line};
use crate::json::escape;
use std::borrow::Cow;
use std::io::{Read, Write};
use std::process::Stdio;

const FNV1A_128_OFFSET: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
const FNV1A_128_PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;

// None means a newer request took the slot while this one ran.
pub(super) fn answer(ask: &Ask, bat: Option<&str>, ticket: &Ticket) -> Option<String> {
    let Some(range) = ask.range() else {
        return Some(reply(ask, "failed", 0, &[]));
    };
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
    let line = match colour(ask, &data, (bat, &range), formatted, ticket)? {
        Colour::Lines { total, lines } => styled(ask, total, &data, &lines),
        Colour::Plain => plain(ask, &data),
        Colour::Failed => reply(ask, "failed", 0, &[]),
    };
    Some(line)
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
    Lines {
        total: Option<usize>,
        lines: Vec<Line>,
    },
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
) -> Option<Colour> {
    if ticket.superseded() {
        return None;
    }
    let json = formatted.then(|| json_argv(bat, range)).flatten();
    let (inner, formatted) = colour_argv(&ask.source, bat, range, json);
    let full = codeargv::jail_argv(&inner);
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
    if let Some(mut pipe) = stdout {
        let _ = pipe.read_to_end(&mut out);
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
        return Some(Colour::Lines {
            total: None,
            lines: sgr::parse(&out),
        });
    }
    // The script's first line is the formatted line count, or x when jq refused the file and bat coloured it as it is.
    let Some(split) = out.iter().position(|&b| b == b'\n') else {
        return Some(Colour::Failed);
    };
    let lines = sgr::parse(&out[split + 1..]);
    Some(match std::str::from_utf8(&out[..split]).map(str::trim) {
        Ok("x") => Colour::Lines { total: None, lines },
        Ok(count) => count.parse().map_or(Colour::Failed, |total| Colour::Lines {
            total: Some(total),
            lines,
        }),
        Err(_) => Colour::Failed,
    })
}

fn styled(ask: &Ask, formatted: Option<usize>, source: &[u8], lines: &[Line]) -> String {
    let total = formatted.unwrap_or_else(|| line_count(source));
    let mut answer = reply_at(ask, "styled", ask.first, total, lines, Some(source));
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

fn reply_at(
    ask: &Ask,
    state: &str,
    first: usize,
    total: usize,
    lines: &[Line],
    source: Option<&[u8]>,
) -> String {
    let mut out = format!(
        r#"{{"t":"code","token":{},"slot":"{}","state":"{}","first":{},"total":{}"#,
        ask.token,
        escape(&ask.slot),
        state,
        first,
        total
    );
    if let Some(source) = source {
        use std::fmt::Write as _;
        let _ = write!(out, r#","rev":"{:032x}""#, source_revision(source));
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
