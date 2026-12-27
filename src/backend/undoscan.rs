// Proves a journal text is byte for byte what undostage.rs writes and marks its records, building no value; any other text is the full parse's to judge.
use crate::backend::undocodec::{checked_path, checked_text, KNOWN_KINDS, MAX_OP, MAX_PATH, MAX_READ_ENTRIES, MAX_STEPS, MAX_TEXT, VERSION};
use crate::backend::undorebase::RebaseMap;
use crate::backend::undoshare::ClaimOrder;
use crate::json::escape;
use crate::jsondoc::{Json, INDENT};
use crate::jsonstring::parse_string;
use flea::bytename::ExactText as _;
use std::borrow::Cow;
use std::ops::Range;

// A line break and the deepest indent a record reaches, eight levels in a redo's identity times.
const BREAK: &str = "\n                    ";
const FIRST_PRINTABLE: u8 = 0x20;

// What a step field holds; Filled and Texts are written only when they hold something.
#[derive(Clone, Copy)]
enum Is { Path, Text, Filled, Texts, Link, Id, U32, U64, Nonce, One, Born, Raw }

// Name, shape, and whether the writer always writes it, in the order the encoders write them.
type Field = (&'static str, Is, bool);

const MOVED: &[Field] = &[("from", Is::Path, true), ("to", Is::Path, true), ("before", Is::Id, true), ("after", Is::Id, true), ("fat", Is::One, false)];
const COPIED: &[Field] = &[("from", Is::Path, true), ("to", Is::Path, true), ("src", Is::Id, true), ("made", Is::Id, true),
    ("nonce", Is::Nonce, false), ("merge", Is::One, false), ("fat", Is::One, false)];
const LINKED: &[Field] = &[("path", Is::Path, true), ("id", Is::Id, true), ("src", Is::Path, true), ("kind", Is::Link, true)];
const MADE: &[Field] = &[("path", Is::Path, true), ("id", Is::Id, true)];
const TRASHED: &[Field] = &[("path", Is::Path, true), ("uri", Is::Text, true), ("before", Is::Texts, false), ("time", Is::Filled, false), ("dir", Is::Id, false)];
const MODE: &[Field] = &[("path", Is::Path, true), ("before", Is::U32, true), ("after", Is::U32, true), ("dev", Is::U64, true),
    ("ino", Is::U64, true), ("born", Is::Born, true), ("gen", Is::U64, false)];
const TAGS: &[Field] = &[("path", Is::Path, true), ("before", Is::Raw, true), ("after", Is::Raw, true), ("dev", Is::U64, true),
    ("ino", Is::U64, true), ("born", Is::Born, true), ("gen", Is::U64, false)];

fn fields(kind: &str) -> Option<&'static [Field]> {
    Some(match kind {
        "m" => MOVED,
        "cp" => COPIED,
        "l" => LINKED,
        "md" | "mf" => MADE,
        "t" => TRASHED,
        "pm" => MODE,
        "tg" => TAGS,
        "c" => &[("path", Is::Path, true)],
        "re" => &[("path", Is::Path, true), ("mode", Is::U32, true)],
        "barrier" => &[],
        _ => return None,
    })
}

// One undo or redo record: its bytes, the manifest nonces it names, and the steps that name a moved item.
pub(crate) struct Record {
    pub at: Range<usize>,
    pub nonces: Vec<u64>,
    pub hits: Vec<Range<usize>>,
    pub order: Option<ClaimOrder>,
}

pub(crate) struct Scan {
    pub push_gen: u64,
    pub job_gen: u64,
    pub undo: Vec<Record>,
    pub redo: Vec<Record>,
}

pub(crate) fn scan(text: &str, map: &RebaseMap) -> Option<Scan> {
    #[cfg(test)]
    crate::backend::undoprobe::decode();
    let mut cursor = Cursor { text, at: 0, map, named: false, nonces: Vec::new() };
    let scan = cursor.document()?;
    (cursor.at == text.len()).then_some(scan)
}

struct Cursor<'a> {
    text: &'a str,
    at: usize,
    map: &'a RebaseMap,
    // Set when an identity of the step being read is one the map moves.
    named: bool,
    nonces: Vec<u64>,
}

impl<'a> Cursor<'a> {
    fn lit(&mut self, want: &str) -> Option<()> {
        self.text.as_bytes()[self.at..].starts_with(want.as_bytes()).then(|| self.at += want.len())
    }

    fn line(&mut self, depth: usize) -> Option<()> {
        self.lit(BREAK.get(..1 + INDENT.len() * depth)?)
    }

    // `lead` is the comma after an earlier member, or nothing; a miss moves nothing, so an optional key can be tried.
    fn key(&mut self, lead: &str, depth: usize, name: &str) -> Option<()> {
        let start = self.at;
        let found = self.lit(lead).and_then(|()| self.line(depth)).and_then(|()| self.lit("\""))
            .and_then(|()| self.lit(name)).and_then(|()| self.lit("\": "));
        if found.is_none() {
            self.at = start;
        }
        found
    }

    fn close(&mut self, depth: usize, bracket: &str) -> Option<()> {
        self.line(depth)?;
        self.lit(bracket)
    }

    // Items sit one level below `depth`; an empty list is `[]`.
    fn list(&mut self, depth: usize, most: usize, mut item: impl FnMut(&mut Self) -> Option<()>) -> Option<()> {
        self.lit("[")?;
        if self.lit("]").is_some() {
            return Some(());
        }
        for _ in 0..most {
            self.line(depth + 1)?;
            item(self)?;
            if self.lit(",").is_none() {
                return self.close(depth, "]");
            }
        }
        None
    }

    fn number(&mut self) -> Option<u64> {
        let start = self.at;
        let mut value = 0u64;
        while let Some(digit) = self.text.as_bytes().get(self.at).filter(|b| b.is_ascii_digit()) {
            value = value.checked_mul(10)?.checked_add(u64::from(digit - b'0'))?;
            self.at += 1;
        }
        let len = self.at - start;
        (len == 1 || (len > 1 && self.text.as_bytes()[start] != b'0')).then_some(value)
    }

    fn small(&mut self) -> Option<u32> {
        u32::try_from(self.number()?).ok()
    }

    fn signed(&mut self) -> Option<()> {
        let negative = self.lit("-").is_some();
        let value = self.number()?;
        let most = i64::MAX as u64 + u64::from(negative);
        (value <= most && !(negative && value == 0)).then_some(())
    }

    // Borrowed when it is plain; an escaped one is decoded and must escape back to the same bytes.
    fn string(&mut self) -> Option<Cow<'a, str>> {
        let quote = self.at;
        self.lit("\"")?;
        let rest = &self.text[self.at..];
        let stop = memchr::memchr2(b'"', b'\\', rest.as_bytes())?;
        if rest.as_bytes()[stop] == b'"' {
            let plain = &rest[..stop];
            self.at += stop + 1;
            return (!plain.bytes().fold(false, |found, b| found | (b < FIRST_PRINTABLE))).then_some(Cow::Borrowed(plain));
        }
        let mut end = quote;
        let decoded = parse_string(self.text.as_bytes(), &mut end).ok()?;
        self.at = end;
        (escape(&decoded) == self.text[quote + 1..end - 1]).then_some(Cow::Owned(decoded))
    }

    fn path(&mut self) -> Option<()> {
        match self.string()? {
            Cow::Borrowed(plain) => (plain.starts_with('/') && plain.len() <= MAX_PATH).then_some(()),
            Cow::Owned(text) => {
                let value = Json::Str(text);
                let path = checked_path(&value)?;
                (value.as_str() == Some(&*path.exact_text())).then_some(())
            }
        }
    }

    fn words(&mut self) -> Option<Cow<'a, str>> {
        self.string().filter(|text| match text {
            Cow::Borrowed(plain) => plain.len() <= MAX_TEXT,
            Cow::Owned(text) => checked_text(&Json::Str(text.to_string())).is_some(),
        })
    }

    fn pair(&mut self, depth: usize, second: impl Fn(&mut Self) -> Option<()>, first: impl Fn(&mut Self) -> Option<()>) -> Option<()> {
        self.lit("[")?;
        self.line(depth + 1)?;
        first(self)?;
        self.lit(",")?;
        self.line(depth + 1)?;
        second(self)?;
        self.close(depth, "]")
    }

    fn born(&mut self, depth: usize) -> Option<()> {
        if self.lit("null").is_some() {
            return Some(());
        }
        self.pair(depth, |c| c.small().map(drop), |c| c.number().map(drop))
    }

    // `depth` is the level the object itself sits at, here and below.
    fn identity(&mut self, depth: usize) -> Option<()> {
        let inner = depth + 1;
        self.lit("{")?;
        self.key("", inner, "d")?;
        let dev = self.number()?;
        self.key(",", inner, "i")?;
        let ino = self.number()?;
        self.key(",", inner, "k")?;
        let kind = self.small().filter(|kind| KNOWN_KINDS.contains(kind))?;
        self.key(",", inner, "l")?;
        self.number()?;
        for name in ["m", "c"] {
            self.key(",", inner, name)?;
            self.pair(inner, Self::signed, Self::signed)?;
        }
        self.key(",", inner, "b")?;
        self.born(inner)?;
        self.named |= self.map.names((dev, ino, kind));
        self.close(depth, "}")
    }

    fn value(&mut self, is: Is, depth: usize) -> Option<()> {
        match is {
            Is::Path => self.path(),
            Is::Text => self.words().map(drop),
            Is::Filled => self.words().filter(|text| !text.is_empty()).map(drop),
            Is::Texts => self.text.as_bytes().get(self.at + 1).filter(|next| **next != b']')
                .and_then(|_| self.list(depth, usize::MAX, |c| c.words().map(drop))),
            Is::Link => self.string().filter(|kind| ["relative", "absolute", "hard"].contains(&&**kind)).map(drop),
            Is::Id => self.identity(depth),
            Is::U32 => self.small().map(drop),
            Is::U64 => self.number().map(drop),
            Is::Nonce => self.number().map(|nonce| self.nonces.push(nonce)),
            Is::One => self.number().filter(|one| *one == 1).map(drop),
            Is::Born => self.born(depth),
            Is::Raw => match self.lit("null") {
                Some(()) => Some(()),
                None => self.list(depth, crate::backend::tags::MAX_VALUE, |c| c.small().filter(|byte| *byte <= u32::from(u8::MAX)).map(drop)),
            },
        }
    }

    fn step(&mut self, depth: usize) -> Option<()> {
        self.lit("{")?;
        self.key("", depth + 1, "k")?;
        let kind = self.string()?;
        for (name, is, always) in fields(&kind)? {
            match self.key(",", depth + 1, name) {
                Some(()) => self.value(*is, depth + 1)?,
                None if *always => return None,
                None => {}
            }
        }
        self.close(depth, "}")
    }

    fn replay_step(&mut self, depth: usize) -> Option<()> {
        let inner = depth + 1;
        self.lit("{")?;
        self.key("", inner, "s")?;
        self.step(inner)?;
        self.key(",", inner, "in")?;
        if self.lit("null").is_none() {
            self.identity(inner)?;
        }
        self.key(",", inner, "parent")?;
        if self.lit("null").is_none() {
            self.pair(inner, |c| c.identity(inner + 1), Self::path)?;
        }
        if self.key(",", inner, "dir").is_some() {
            self.identity(inner)?;
        }
        self.close(depth, "}")
    }

    // A redo the undo refused to arm keeps its sentence instead of steps.
    fn refusal(&mut self, depth: usize) -> Option<()> {
        self.lit("{")?;
        self.key("", depth + 1, "where")?;
        self.words()?;
        self.key(",", depth + 1, "path")?;
        self.string()?;
        self.key(",", depth + 1, "msg")?;
        self.words()?;
        self.close(depth, "}")
    }

    fn record(&mut self, depth: usize, step: fn(&mut Self, usize) -> Option<()>, refusals: bool) -> Option<Record> {
        let (start, inner) = (self.at, depth + 1);
        let mut hits = Vec::new();
        self.lit("{")?;
        if refusals && self.key("", inner, "err").is_some() {
            self.refusal(inner)?;
        } else {
            self.key("", inner, "op")?;
            self.string().filter(|op| !op.is_empty() && op.len() <= MAX_OP && !op.contains('\0'))?;
            self.key(",", inner, "steps")?;
            self.list(inner, MAX_STEPS, |c| {
                let from = c.at;
                c.named = false;
                step(c, inner + 1)?;
                if c.named {
                    hits.push(from..c.at);
                } else {
                    #[cfg(test)]
                    if !c.map.is_empty() { crate::backend::undoprobe::visit(); }
                }
                Some(())
            })?;
        }
        let order = if !refusals && self.key(",", inner, "claim").is_some() {
            self.lit("[")?;
            self.line(inner + 1)?;
            let generation = self.number()?;
            self.lit(",")?;
            self.line(inner + 1)?;
            let sequence = self.number()?;
            self.close(inner, "]")?;
            Some(ClaimOrder { generation, sequence })
        } else {
            None
        };
        self.close(depth, "}")?;
        Some(Record { at: start..self.at, nonces: std::mem::take(&mut self.nonces), hits, order })
    }

    fn document(&mut self) -> Option<Scan> {
        let (mut undo, mut redo) = (Vec::new(), Vec::new());
        self.lit("{")?;
        self.key("", 1, "v")?;
        self.small().filter(|version| *version == VERSION)?;
        self.key(",", 1, "gen")?;
        let push_gen = self.number()?;
        let job_gen = match self.key(",", 1, "jobGen") {
            Some(()) => self.number().filter(|job_gen| *job_gen != 0)?,
            None => 0,
        };
        self.key(",", 1, "undo")?;
        self.list(1, MAX_READ_ENTRIES, |c| c.record(2, Self::step, false).map(|record| undo.push(record)))?;
        self.key(",", 1, "redo")?;
        self.list(1, MAX_READ_ENTRIES, |c| c.record(2, Self::replay_step, true).map(|record| redo.push(record)))?;
        self.close(0, "}")?;
        self.lit("\n")?;
        Some(Scan { push_gen, job_gen, undo, redo })
    }
}

#[cfg(test)]
#[path = "undoscan_tests.rs"]
mod tests;
