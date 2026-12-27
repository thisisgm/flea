//! The listing subset of the backend's JSON-lines protocol.

use crate::json::escape;
use std::borrow::Cow;
use std::io::{self, Write};

#[path = "protocol_row.rs"]
mod row;
#[path = "protocol_scan.rs"]
mod scan;
#[path = "protocol_stream.rs"]
mod stream;

#[derive(Debug, PartialEq)]
pub enum Request<'a> {
    List {
        path: &'a str,
        first: usize,
        select: Option<&'a str>,
    },
    Window {
        start: usize,
        count: usize,
    },
    Quit,
}

impl Request<'_> {
    /// Writes and flushes exactly one request line, escaping paths as data.
    pub fn write_to(&self, output: &mut impl Write) -> io::Result<()> {
        match self {
            Self::List {
                path,
                first,
                select,
            } => {
                write!(
                    output,
                    "{{\"c\":\"list\",\"path\":\"{}\",\"first\":{first},\"hidden\":false",
                    escape(path)
                )?;
                if let Some(select) = select {
                    write!(output, ",\"select\":\"{}\"", escape(select))?;
                }
                writeln!(output, "}}")?;
            }
            Self::Window { start, count } => writeln!(
                output,
                "{{\"c\":\"window\",\"start\":{start},\"count\":{count}}}"
            )?,
            Self::Quit => writeln!(output, "{{\"c\":\"quit\"}}")?,
        }
        output.flush()
    }
}

/// The fields of one `rows` entry a list row draws, read from docs/protocol.md "rows".
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RowFacts {
    /// Original listing index when a client holds facts for disjoint visible rows.
    pub listing_index: Option<usize>,
    /// The lstat identity of this displayed source, carried into inline rename.
    pub source: Option<String>,
    pub depth: usize,
    pub open: bool,
    pub name: String,
    /// True if the folder's .hidden file lists this name.
    pub rule_hidden: bool,
    pub dir: bool,
    pub size: u64,
    pub mtime: i64,
    pub birth: Option<i64>,
    pub mode: u32,
    pub icon: String,
    pub link: Option<String>,
    /// False only when the backend sends `"x":false`: the mount has no real modes, so `mode` marks no executable.
    pub real_modes: bool,
    /// True only when the backend sends `"t":false`: no thumbnailer can picture this row, so no view asks for one.
    pub thumbless: bool,
    /// The row's Kind description, `kinds[k]` of its reply; empty when the reply names none.
    pub kind: String,
    /// The folder size the live answer walked inline for this row, from its `z` pairs; None when it named none.
    pub inline: Option<u64>,
    /// The optional tg field; absent rows do not latch a folder's tag slot.
    pub tags: Option<Vec<String>>,
    /// The optional em field from `user.sync.status` xattrs; empty when absent.
    pub emblems: crate::ui_logic_plugin_settings::emblems::EmblemPair,
}

/// A folder opened in place in a listing, with what its own read answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenFolder {
    /// Its row's name under the listed folder, `A/B` when nested.
    pub name: String,
    /// Whether this user can create entries in it; false when the reply does not say.
    pub writable: bool,
    /// Device and inode of the directory that was read.
    pub identity: Option<(u64, u64)>,
}

/// What a folder listing's `listed` line says beside its path and count.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderFacts {
    /// Device and inode from the directory handle that produced the listing.
    pub identity: Option<(u64, u64)>,
    pub open: Vec<OpenFolder>,
    /// The storage class `fsinfo` names: `network`, `phone`, `usb` or empty for local.
    pub class: Option<String>,
}

// Sample input: [{"n":"A","w":false,"dev":56,"ino":12},{"n":"A/B","w":true,"dev":56,"ino":14}]
fn open_folders(line: &str, at: &mut usize) -> Result<Vec<OpenFolder>, String> {
    use crate::jsondoc::{parse, Json};
    let from = *at;
    scan::skip_value(line, at, 1)?;
    let Ok(Json::Arr(folders)) = parse(&line[from..*at]) else {
        return Ok(Vec::new());
    };
    Ok(folders
        .iter()
        .filter_map(|folder| {
            let number = |key| match folder.get(key) {
                Some(Json::Num(text)) => text.parse::<u64>().ok(),
                _ => None,
            };
            Some(OpenFolder {
                name: folder.get("n")?.as_str()?.to_owned(),
                writable: folder.get("w").and_then(Json::as_bool) == Some(true),
                identity: number("dev").zip(number("ino")),
            })
        })
        .collect())
}

#[derive(Debug, PartialEq)]
pub enum Reply {
    Listed {
        path: String,
        total: usize,
    },
    Rows {
        start: usize,
        rows: Vec<RowFacts>,
        listing: usize,
    },
    Error {
        operation: String,
        path: String,
        message: String,
        mode: u32,
    },
    Other,
}

/// Outcome of a refused Undo, kept separate from the underlying error message.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UndoProgress {
    pub retry: bool,
    pub completed: usize,
    pub total: usize,
}

impl UndoProgress {
    pub fn from_wire(value: &crate::jsondoc::Json) -> Option<Self> {
        use crate::jsondoc::Json;
        let count = |key| match value.get(key)? {
            Json::Num(text) => text.parse::<usize>().ok(),
            _ => None,
        };
        let retry = value.get("retry")?.as_bool()?;
        let completed = count("completed")?;
        let total = count("total")?;
        Self::checked(retry, completed, total)
    }

    pub fn checked(retry: bool, completed: usize, total: usize) -> Option<Self> {
        (completed <= total).then_some(Self { retry, completed, total })
    }
}

/// One decoded reply line paired with root envelope metadata read in the same pass.
#[derive(Debug, PartialEq)]
pub struct ReplyEnvelope<'a> {
    pub reply: Reply,
    /// The root `"t"` value when `reply` is `Reply::Other`, borrowed when unescaped.
    pub other_kind: Option<Cow<'a, str>>,
    /// The root `"gen"` field: `None` when absent, `Some(Ok(n))` when a valid `usize`, `Some(Err(()))` when invalid.
    pub generation: Option<Result<usize, ()>>,
    /// The root `"w"` field: false only when `"w":false`, true otherwise.
    pub writable: bool,
    /// The root `"changed"` field when present as a valid `usize`.
    pub changed: Option<usize>,
    /// The row count a contents refresh will use for its following window.
    pub contents_window_count: Option<usize>,
    /// The root `"pickerGen"` field: the number of the listing request this line answers.
    pub request: Option<usize>,
    /// The root `"folderDev"`, `"folderIno"`, `"open"` and `"class"` fields.
    pub folder: FolderFacts,
    /// Optional structured progress on an error from reversing an Undo entry.
    pub undo: UndoProgress,
}

/// Reads fields from their own object, so nested row keys cannot impersonate the envelope.
/// Sample input: {"t":"listed","path":"/files","n":1}
/// Sample input: {"t":"rows","start":0,"listing":1,"rows":[{"n":"a.txt"}]}
/// Sample input: {"t":"error","where":"window","path":"/files","msg":"refused"}
pub fn parse_reply(line: &str) -> Result<Reply, String> {
    parse_reply_envelope(line).map(|envelope| envelope.reply)
}

/// Parses one backend reply and its envelope metadata (`gen`, `w`, `changed`, `t`) in a single pass.
/// Sample input: {"t":"listed","path":"/files","n":1,"w":false,"gen":2,"changed":3}
pub fn parse_reply_envelope(line: &str) -> Result<ReplyEnvelope<'_>, String> {
    stream::decode_envelope(line)
}

#[cfg(test)]
#[path = "protocol_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "protocol_parity_tests.rs"]
mod parity_tests;
