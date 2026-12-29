use std::borrow::Cow;

#[path = "contentsscan.rs"]
mod scan;
use scan::Scanner;

#[path = "contentsstream.rs"]
mod stream;
pub(super) use stream::Records;

#[cfg(test)]
#[path = "contentsparse_tests.rs"]
mod tests;

/// The longest matching line reported whole; a longer one is reported as the text around its match.
pub(super) const LINE_LIMIT: usize = 4096;

#[derive(Debug)]
pub(super) struct Hit {
    pub path: Vec<u8>,
    pub line_no: usize,
    pub text: String,
}

pub(super) enum Record {
    Hit(Hit),
    End { path: Vec<u8>, binary: bool },
    Summary(usize),
    Begin,
}

fn read_bytes_obj<'a>(s: &mut Scanner<'a>) -> Result<Cow<'a, [u8]>, String> {
    let mut text: Option<Cow<'a, str>> = None;
    let mut b64: Option<Cow<'a, str>> = None;
    s.for_each_member(|s, key| match key {
        "text" => {
            text = Some(s.read_str()?);
            Ok(())
        }
        "bytes" => {
            b64 = Some(s.read_str()?);
            Ok(())
        }
        _ => s.skip_value(1),
    })?;
    match (text, b64) {
        (Some(Cow::Borrowed(t)), None) => Ok(Cow::Borrowed(t.as_bytes())),
        (Some(Cow::Owned(t)), None) => Ok(Cow::Owned(t.into_bytes())),
        (None, Some(encoded)) => base64(&encoded).map(Cow::Owned),
        _ => Err("invalid ripgrep byte string".into()),
    }
}

type Submatch<'a> = (usize, Cow<'a, [u8]>);

fn read_first_submatch<'a>(s: &mut Scanner<'a>) -> Result<Option<Submatch<'a>>, String> {
    s.consume(b'[')?;
    s.skip_ws();
    if s.peek() == Some(b']') {
        s.at += 1;
        return Ok(None);
    }
    let mut start: Option<usize> = None;
    let mut matched: Option<Cow<'a, [u8]>> = None;
    s.for_each_member(|s, key| match key {
        "start" => {
            start = s.read_uint()?;
            Ok(())
        }
        "match" => {
            matched = Some(read_bytes_obj(s)?);
            Ok(())
        }
        _ => s.skip_value(2),
    })?;
    loop {
        s.skip_ws();
        match s.peek() {
            Some(b',') => {
                s.at += 1;
                s.skip_value(2)?;
            }
            Some(b']') => {
                s.at += 1;
                break;
            }
            _ => return Err("invalid ripgrep submatches".into()),
        }
    }
    Ok(start.zip(matched))
}

fn validate_relative(raw: &[u8]) -> Result<&[u8], String> {
    let path = raw.strip_prefix(b"./").unwrap_or(raw);
    if path.is_empty()
        || path[0] == b'/'
        || memchr::memchr(0, path).is_some()
        || path
            .split(|&b| b == b'/')
            .any(|part| part.is_empty() || part == b"." || part == b"..")
    {
        return Err("ripgrep returned a path outside its scope".into());
    }
    Ok(path)
}

const MISSING_SEARCHES: &str = "missing ripgrep search count";

fn read_searches(s: &mut Scanner<'_>) -> Result<Result<usize, &'static str>, String> {
    let mut searches = Err(MISSING_SEARCHES);
    s.skip_ws();
    if s.peek() != Some(b'{') {
        s.skip_value(1)?;
        return Ok(searches);
    }
    s.for_each_member(|s, key| {
        if key == "searches" {
            s.skip_ws();
            if matches!(s.peek(), Some(b'-' | b'0'..=b'9')) {
                searches = s.read_uint()?.ok_or("invalid ripgrep search count");
                return Ok(());
            }
            searches = Err(MISSING_SEARCHES);
        }
        s.skip_value(2)
    })?;
    Ok(searches)
}

fn parse_data(kind: &str, s: &mut Scanner<'_>) -> Result<Record, String> {
    match kind {
        "begin" => {
            s.skip_value(0)?;
            Ok(Record::Begin)
        }
        "summary" => {
            let mut searches = Err(MISSING_SEARCHES);
            s.skip_ws();
            if s.peek() != Some(b'{') {
                return Err(MISSING_SEARCHES.into());
            }
            s.for_each_member(|s, key| match key {
                "stats" => {
                    searches = read_searches(s)?;
                    Ok(())
                }
                _ => s.skip_value(1),
            })?;
            Ok(Record::Summary(searches?))
        }
        "end" => {
            let mut path: Option<Cow<'_, [u8]>> = None;
            let mut binary = false;
            s.for_each_member(|s, key| match key {
                "path" => {
                    path = Some(read_bytes_obj(s)?);
                    Ok(())
                }
                "binary_offset" => {
                    s.skip_ws();
                    if s.bytes[s.at..].starts_with(b"null") {
                        s.at += 4;
                        binary = false;
                        Ok(())
                    } else {
                        s.skip_value(1)?;
                        binary = true;
                        Ok(())
                    }
                }
                _ => s.skip_value(1),
            })?;
            let raw = path.ok_or("missing ripgrep path")?;
            let valid = validate_relative(&raw)?;
            Ok(Record::End {
                path: if binary { valid.to_vec() } else { Vec::new() },
                binary,
            })
        }
        "match" => parse_match(s),
        _ => Err("unexpected ripgrep record type".into()),
    }
}

fn parse_match(s: &mut Scanner<'_>) -> Result<Record, String> {
    let mut path: Option<Cow<'_, [u8]>> = None;
    let mut line_no: Option<usize> = None;
    let mut line: Option<Cow<'_, [u8]>> = None;
    let mut submatch: Option<(usize, Cow<'_, [u8]>)> = None;
    s.for_each_member(|s, key| match key {
        "path" => {
            path = Some(read_bytes_obj(s)?);
            Ok(())
        }
        "line_number" => {
            line_no = s.read_uint()?.filter(|&n| n > 0);
            Ok(())
        }
        "lines" => {
            line = Some(read_bytes_obj(s)?);
            Ok(())
        }
        "submatches" => {
            submatch = read_first_submatch(s)?;
            Ok(())
        }
        _ => s.skip_value(1),
    })?;
    let path = validate_relative(&path.ok_or("missing ripgrep path")?)?.to_vec();
    let line_no = line_no.ok_or("invalid ripgrep line number")?;
    let raw_line = line.ok_or("missing ripgrep matching line")?;
    let mut bytes: &[u8] = &raw_line;
    if let Some(stripped) = bytes.strip_suffix(b"\n") {
        bytes = stripped.strip_suffix(b"\r").unwrap_or(stripped);
    }
    if memchr::memchr(0, bytes).is_some() {
        return Ok(Record::End { path, binary: true });
    }
    let (start, matched) = submatch.ok_or("missing ripgrep match")?;
    let whole = bytes.len() <= LINE_LIMIT
        && bytes
            .get(start..)
            .is_some_and(|rest| rest.starts_with(&matched));
    let mut text = whole
        .then(|| String::from_utf8_lossy(bytes))
        .filter(|text| text.len() <= LINE_LIMIT)
        .unwrap_or_else(|| String::from_utf8_lossy(stream::around(bytes, &matched)))
        .into_owned();
    if text.len() > LINE_LIMIT {
        text.truncate(text.floor_char_boundary(LINE_LIMIT));
    }
    Ok(Record::Hit(Hit {
        path,
        line_no,
        text,
    }))
}

// Sample input: {"type":"begin","data":{"path":{"text":"./notes.txt"}}}
pub(super) fn parse(line: &[u8]) -> Result<Record, String> {
    let text = std::str::from_utf8(line).map_err(|_| "ripgrep JSON was not UTF-8")?;
    let mut scanner = Scanner::new(text);
    let mut kind: Option<Cow<'_, str>> = None;
    let mut parsed = None;
    let mut data_span = None;
    scanner.for_each_member(|s, key| match key {
        "type" => {
            parsed = None;
            s.skip_ws();
            kind = if s.peek() == Some(b'"') {
                Some(s.read_str()?)
            } else {
                s.skip_value(0)?;
                None
            };
            Ok(())
        }
        "data" => {
            let start = s.at;
            parsed = kind.as_deref().map(|kind| parse_data(kind, s));
            // A later type or data can replace this answer, including a record error.
            if !matches!(parsed, Some(Ok(_))) {
                s.at = start;
                s.skip_value(0)?;
            }
            data_span = Some((start, s.at));
            Ok(())
        }
        _ => s.skip_value(0),
    })?;
    scanner.skip_ws();
    if scanner.at != scanner.bytes.len() {
        return Err("trailing tokens in ripgrep JSON".into());
    }
    let kind = kind.ok_or("missing ripgrep record type")?;
    if let Some(result) = parsed {
        return result;
    }
    let (start, end) = data_span.ok_or(if kind == "summary" {
        MISSING_SEARCHES
    } else {
        "missing ripgrep record data"
    })?;
    let mut sub = Scanner::new(&text[start..end]);
    parse_data(&kind, &mut sub)
}

fn base64(text: &str) -> Result<Vec<u8>, String> {
    if !text.len().is_multiple_of(4) {
        return Err("invalid ripgrep base64".into());
    }
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let digit = |b| match b {
        b'A'..=b'Z' => Ok(b - b'A'),
        b'a'..=b'z' => Ok(b - b'a' + 26),
        b'0'..=b'9' => Ok(b - b'0' + 52),
        b'+' => Ok(62),
        b'/' => Ok(63),
        _ => Err("invalid ripgrep base64".to_owned()),
    };
    let chunks = text.as_bytes().as_chunks::<4>().0;
    let count = chunks.len();
    for (index, chunk) in chunks.iter().enumerate() {
        let a = digit(chunk[0])?;
        let b = digit(chunk[1])?;
        out.push(a << 2 | b >> 4);
        if chunk[2] == b'=' {
            if chunk[3] != b'=' || b & 15 != 0 || index + 1 != count {
                return Err("invalid ripgrep base64 padding".into());
            }
            continue;
        }
        let c = digit(chunk[2])?;
        out.push(b << 4 | c >> 2);
        if chunk[3] == b'=' {
            if c & 3 != 0 || index + 1 != count {
                return Err("invalid ripgrep base64 padding".into());
            }
        } else {
            out.push(c << 6 | digit(chunk[3])?);
        }
    }
    Ok(out)
}
