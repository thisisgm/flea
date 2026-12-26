use super::LINE_LIMIT;
use memchr::memmem::Finder;
use std::fmt::Write;

const CONTEXT_BEFORE: usize = 32;
// A record this short is kept whole; a longer one is thinned while it arrives.
const WHOLE_RECORD: usize = 64 * 1024;
// Longer than any path in a record, even with every byte escaped, so only a matching line is ever cut.
const STRING_LIMIT: usize = 32 * 1024;
// The longest JSON escape, "\u001f".
const ESCAPE_BYTES: usize = 6;
const RECORD_LIMIT: usize = 64 * 1024 * 1024;

/// Splits ripgrep's output into records, keeping only the part of a huge line that holds its first match.
pub(crate) struct Records {
    pending: Vec<u8>,
    thin: Option<Thin>,
    query: Finder<'static>,
}

impl Records {
    pub(crate) fn new(query: &str) -> Self {
        Records {
            pending: Vec::new(),
            thin: None,
            query: Finder::new(&escaped(query)).into_owned(),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Calls `on_record` with each finished record; false means one was over the limit.
    pub(crate) fn feed(
        &mut self,
        mut chunk: &[u8],
        mut on_record: impl FnMut(&[u8]) -> Result<(), String>,
    ) -> Result<bool, String> {
        while !chunk.is_empty() {
            let end = memchr::memchr(b'\n', chunk);
            let part = &chunk[..end.unwrap_or(chunk.len())];
            chunk = &chunk[end.map_or(chunk.len(), |at| at + 1)..];
            if self.thin.is_none() && self.pending.len() + part.len() > WHOLE_RECORD {
                let whole = std::mem::take(&mut self.pending);
                let mut thin = Thin::default();
                thin.feed(&whole, &mut self.pending, &self.query);
                self.thin = Some(thin);
            }
            match &mut self.thin {
                Some(thin) => thin.feed(part, &mut self.pending, &self.query),
                None => self.pending.extend_from_slice(part),
            }
            if self.pending.len() > RECORD_LIMIT {
                return Ok(false);
            }
            if end.is_some() {
                self.thin = None;
                on_record(&self.pending)?;
                self.pending.clear();
            }
        }
        Ok(true)
    }
}

// The query as ripgrep's JSON writer spells it inside a string.
fn escaped(query: &str) -> String {
    let mut out = String::new();
    for c in query.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\0'..='\u{1f}' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            _ => out.push(c),
        }
    }
    out
}

/// Copies one record, cutting strings over STRING_LIMIT down to their first match and leaving out every submatch after the first.
#[derive(Default)]
struct Thin {
    in_string: bool,
    escaped: bool,
    start: usize,
    text: Text,
    depth: usize,
    list: List,
}

/// How far the string being copied has got: its match still to come, its match kept, or enough kept.
#[derive(Default, PartialEq)]
enum Text {
    #[default]
    Seek,
    Found,
    Full,
}

/// Whether the submatches are being read, and whether the first one is over.
#[derive(Default, PartialEq)]
enum List {
    #[default]
    Outside,
    First,
    Rest,
}

// Sample input: {"type":"match","data":{"lines":{"text":"..."},"submatches":[{"start":3},{"start":9}]}}; the list opens at depth 3.
const LIST_DEPTH: usize = 3;

impl Thin {
    fn feed(&mut self, part: &[u8], out: &mut Vec<u8>, query: &Finder) {
        let mut at = 0;
        while at < part.len() {
            if self.in_string {
                at = self.string(part, at, out, query);
                continue;
            }
            let byte = part[at];
            at += 1;
            match byte {
                b'"' => {
                    self.in_string = true;
                    self.text = Text::Seek;
                    self.start = out.len() + 1;
                }
                b'{' | b'[' => {
                    self.depth += 1;
                    if byte == b'[' && self.depth == LIST_DEPTH {
                        self.list = List::First;
                    }
                }
                b'}' | b']' => {
                    if self.depth == LIST_DEPTH {
                        self.list = List::Outside;
                    }
                    self.depth = self.depth.saturating_sub(1);
                }
                b',' if self.list == List::First && self.depth == LIST_DEPTH => {
                    self.list = List::Rest;
                }
                _ => {}
            }
            if self.list != List::Rest {
                out.push(byte);
            }
        }
    }

    // Copies the plain run at `at` and the byte that ends it, and returns where to go on.
    fn string(&mut self, part: &[u8], at: usize, out: &mut Vec<u8>, query: &Finder) -> usize {
        let from = (at + usize::from(self.escaped)).min(part.len());
        let end =
            memchr::memchr2(b'"', b'\\', &part[from..]).map_or(part.len(), |more| from + more);
        let closed = part.get(end) == Some(&b'"');
        self.escaped = part.get(end) == Some(&b'\\');
        let next = (end + 1).min(part.len());
        if self.list != List::Rest && self.text != Text::Full {
            out.extend_from_slice(&part[at..if closed { end } else { next }]);
            // cut keeps a trailing backslash at the tail while Seek/Found read on, and boundary() drops it on Full.
            if out.len() - self.start > STRING_LIMIT {
                self.cut(out, query);
            }
        }
        if closed {
            self.in_string = false;
            if self.list != List::Rest {
                out.push(b'"');
            }
        }
        next
    }

    // Drops what lies before the first match, or all but a tail that may hold its beginning, and stops copying once enough follows it.
    fn cut(&mut self, out: &mut Vec<u8>, query: &Finder) {
        // A line that is not UTF-8 comes as base64, where the query cannot be seen, so its beginning is kept.
        if self.text == Text::Seek && out[..self.start].ends_with(b"\"text\":\"") {
            let text = &out[self.start..];
            let mut from = 0;
            let mut first = None;
            while let Some(at) = query.find(&text[from..]).map(|at| from + at) {
                if boundary(text, at) == at {
                    first = Some(at);
                    break;
                }
                from = at + 1;
            }
            if first.is_some() {
                self.text = Text::Found;
            }
            let tail = text
                .len()
                .saturating_sub(query.needle().len() + ESCAPE_BYTES);
            let keep = first
                .unwrap_or(tail)
                .saturating_sub(CONTEXT_BEFORE * ESCAPE_BYTES);
            let keep = boundary(text, keep);
            out.drain(self.start..self.start + keep);
        }
        if out.len() - self.start > STRING_LIMIT {
            self.text = Text::Full;
            out.truncate(self.start + boundary(&out[self.start..], STRING_LIMIT));
        }
    }
}

// The last place at or before `at` where neither an escape nor a character is split.
fn boundary(text: &[u8], at: usize) -> usize {
    let mut at = at.min(text.len());
    while at > 0 && text.get(at).is_some_and(|byte| byte & 0xc0 == 0x80) {
        at -= 1;
    }
    for back in 1..=ESCAPE_BYTES.min(at) {
        let slash = at - back;
        if text[slash] != b'\\' {
            continue;
        }
        let before = text[..=slash]
            .iter()
            .rev()
            .take_while(|&&byte| byte == b'\\')
            .count();
        let length = if text.get(slash + 1) == Some(&b'u') {
            ESCAPE_BYTES
        } else {
            2
        };
        if before % 2 == 1 {
            return if back < length { slash } else { at };
        }
        return at;
    }
    at
}

/// At most LINE_LIMIT bytes of `line`, from just before its first `matched`, cut between characters.
pub(super) fn around<'a>(line: &'a [u8], matched: &'a [u8]) -> &'a [u8] {
    let (line, start) = match memchr::memmem::find(line, matched) {
        Some(start) => (line, start),
        None => (matched, 0),
    };
    let mut from = start.saturating_sub(CONTEXT_BEFORE);
    while from < start && line[from] & 0xc0 == 0x80 {
        from += 1;
    }
    let mut to = (from + LINE_LIMIT).min(line.len());
    while to < line.len() && to > from && line[to] & 0xc0 == 0x80 {
        to -= 1;
    }
    &line[from..to]
}

#[cfg(test)]
#[path = "contentsstream_tests.rs"]
mod tests;
