// Canonical step field tables and scan output records for undoscan.rs.
use std::ops::Range;

// What a step field holds; Filled and Texts are written only when they hold something.
#[derive(Clone, Copy)]
pub(super) enum Is {
    Path,
    Text,
    Filled,
    Texts,
    Link,
    Id,
    U32,
    U64,
    Nonce,
    Tree,
    One,
    Born,
    Raw,
}

// Name, shape, and whether the writer always writes it, in the order the encoders write them.
pub(super) type Field = (&'static str, Is, bool);

const MOVED: &[Field] = &[
    ("from", Is::Path, true),
    ("to", Is::Path, true),
    ("before", Is::Id, true),
    ("after", Is::Id, true),
    ("fat", Is::One, false),
];
const COPIED: &[Field] = &[
    ("from", Is::Path, true),
    ("to", Is::Path, true),
    ("src", Is::Id, true),
    ("made", Is::Id, true),
    ("nonce", Is::Nonce, false),
    ("tree", Is::Tree, false),
    ("merge", Is::One, false),
    ("fat", Is::One, false),
];
const LINKED: &[Field] = &[
    ("path", Is::Path, true),
    ("id", Is::Id, true),
    ("src", Is::Path, true),
    ("kind", Is::Link, true),
];
const MADE: &[Field] = &[("path", Is::Path, true), ("id", Is::Id, true)];
const TRASHED: &[Field] = &[
    ("path", Is::Path, true),
    ("uri", Is::Text, true),
    ("before", Is::Texts, false),
    ("time", Is::Filled, false),
    ("dir", Is::Id, false),
];
const MODE: &[Field] = &[
    ("path", Is::Path, true),
    ("before", Is::U32, true),
    ("after", Is::U32, true),
    ("dev", Is::U64, true),
    ("ino", Is::U64, true),
    ("born", Is::Born, true),
    ("gen", Is::U64, false),
];
const TAGS: &[Field] = &[
    ("path", Is::Path, true),
    ("before", Is::Raw, true),
    ("after", Is::Raw, true),
    ("dev", Is::U64, true),
    ("ino", Is::U64, true),
    ("born", Is::Born, true),
    ("gen", Is::U64, false),
];

pub(super) fn fields(kind: &str) -> Option<&'static [Field]> {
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
}

pub(crate) struct Scan {
    pub push_gen: u64,
    pub job_gen: u64,
    pub undo: Vec<Record>,
    pub redo: Vec<Record>,
}
