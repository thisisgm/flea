//! Single-pass streaming JSON envelope decoder for backend IPC lines.

use crate::protocol::row::{
    decode_rows, read_opt_bool, read_opt_num, read_opt_string, read_string_field, read_usize_field, require_field,
    Field, RowsState,
};
use crate::protocol::scan::{expect_colon, scan_str, skip_value, skip_ws, step_delim, NumVal};
use crate::protocol::{open_folders, FolderFacts, Reply, ReplyEnvelope};
use std::borrow::Cow;

enum KindsState {
    Absent,
    Span(usize, usize),
    Decoded(Vec<String>),
}

enum ZState {
    Empty,
    Span(usize, usize),
    Invalid,
    Pairs(Vec<(usize, u64)>),
}

struct Root<'a> {
    kind: Field<Cow<'a, str>>,
    path: Field<String>,
    total: Field<usize>,
    start: Field<usize>,
    listing: Field<usize>,
    rows: RowsState,
    kinds: KindsState,
    z: ZState,
    operation: Field<String>,
    message: Field<String>,
    mode: Field<u32>,
    generation: Option<Result<usize, ()>>,
    writable: bool,
    changed: Option<usize>,
    request: Option<usize>,
    folder_dev: Option<u64>,
    folder_ino: Option<u64>,
    folder: FolderFacts,
}

impl Default for Root<'_> {
    fn default() -> Self {
        Self {
            kind: Field::Absent,
            path: Field::Absent,
            total: Field::Absent,
            start: Field::Absent,
            listing: Field::Absent,
            rows: RowsState::Absent,
            kinds: KindsState::Absent,
            z: ZState::Empty,
            operation: Field::Absent,
            message: Field::Absent,
            mode: Field::Absent,
            generation: None,
            writable: true,
            changed: None,
            request: None,
            folder_dev: None,
            folder_ino: None,
            folder: FolderFacts::default(),
        }
    }
}

// Sample input: {"t":"rows","start":0,"listing":1,"rows":[{"n":"a.txt","d":false,"s":0,"m":0,"p":33188,"i":"file"}]}
pub(crate) fn decode_envelope(line: &str) -> Result<ReplyEnvelope<'_>, String> {
    let bytes = line.as_bytes();
    let mut at = skip_ws(bytes, 0);
    if bytes.get(at) != Some(&b'{') {
        skip_value(line, &mut at, 0)?;
        at = skip_ws(bytes, at);
        if at != bytes.len() {
            return Err(format!("trailing text at byte {}", at));
        }
        return Err("t must be a string".into());
    }
    let mut root = Root::default();
    at = skip_ws(bytes, at + 1);
    if bytes.get(at) == Some(&b'}') {
        at = skip_ws(bytes, at + 1);
        if at != bytes.len() {
            return Err(format!("trailing text at byte {}", at));
        }
        return Err("t must be a string".into());
    }
    loop {
        at = skip_ws(bytes, at);
        let key = scan_str(line, &mut at)?;
        expect_colon(bytes, &mut at)?;
        parse_root_field(line, &mut at, key.as_ref(), &mut root)?;
        if !step_delim(bytes, &mut at, b'}')? {
            at = skip_ws(bytes, at);
            if at != bytes.len() {
                return Err(format!("trailing text at byte {}", at));
            }
            return finalize(line, root);
        }
    }
}

// Sample input: "path":"/files", with the cursor at the value.
fn parse_root_field<'a>(
    line: &'a str,
    at: &mut usize,
    key: &str,
    root: &mut Root<'a>,
) -> Result<(), String> {
    let is_rows = matches!(&root.kind, Field::Ok(k) if k.as_ref() == "rows");
    match key {
        "t" => {
            root.kind = if line.as_bytes().get(*at) == Some(&b'"') {
                Field::Ok(scan_str(line, at)?)
            } else {
                skip_value(line, at, 1)?;
                Field::Err("t must be a string")
            };
        }
        "path" => root.path = read_string_field(line, at, 1, "path must be a string")?,
        "n" => root.total = read_usize_field(line, at, 1, "n must be an unsigned integer")?,
        "start" => root.start = read_usize_field(line, at, 1, "start must be an unsigned integer")?,
        "listing" => {
            root.listing = read_usize_field(line, at, 1, "listing must be an unsigned integer")?
        }
        "rows" => {
            if is_rows {
                root.rows = decode_rows(line, at, 1)?;
            } else {
                let start = *at;
                skip_value(line, at, 1)?;
                root.rows = RowsState::Span(start, *at);
            }
        }
        "kinds" => {
            if is_rows {
                root.kinds = KindsState::Decoded(decode_kinds(line, at, 1)?);
            } else {
                let start = *at;
                skip_value(line, at, 1)?;
                root.kinds = KindsState::Span(start, *at);
            }
        }
        "z" => {
            if is_rows {
                root.z = decode_z(line, at, 1)?;
            } else {
                let start = *at;
                skip_value(line, at, 1)?;
                root.z = ZState::Span(start, *at);
            }
        }
        "where" => root.operation = read_string_field(line, at, 1, "where must be a string")?,
        "msg" => root.message = read_string_field(line, at, 1, "msg must be a string")?,
        "mode" => {
            root.mode = match read_opt_num(line, at, 1)? {
                Some(num) => match num.as_u32() {
                    Some(value) => Field::Ok(value),
                    None => Field::Err("mode must fit a mode"),
                },
                None => Field::Err("mode must be an unsigned integer"),
            };
        }
        "gen" => {
            root.generation = Some(
                read_opt_num(line, at, 1)?
                    .and_then(NumVal::as_usize)
                    .ok_or(()),
            );
        }
        "w" => root.writable = read_opt_bool(line, at, 1)? != Some(false),
        "changed" => root.changed = read_opt_num(line, at, 1)?.and_then(NumVal::as_usize),
        "pickerGen" => root.request = read_opt_num(line, at, 1)?.and_then(NumVal::as_usize),
        "folderDev" => root.folder_dev = read_opt_num(line, at, 1)?.and_then(NumVal::as_u64),
        "folderIno" => root.folder_ino = read_opt_num(line, at, 1)?.and_then(NumVal::as_u64),
        "open" => root.folder.open = open_folders(line, at)?,
        "class" => root.folder.class = read_opt_string(line, at, 1)?,
        _ => skip_value(line, at, 1)?,
    }
    Ok(())
}

fn finalize<'a>(line: &'a str, root: Root<'a>) -> Result<ReplyEnvelope<'a>, String> {
    let Root {
        kind,
        path,
        total,
        start,
        listing,
        rows,
        kinds,
        z,
        operation,
        message,
        mode,
        generation,
        writable,
        changed,
        request,
        folder_dev,
        folder_ino,
        folder,
    } = root;
    let kind = require_field(kind, "t must be a string")?;
    let (reply, other_kind) = match kind.as_ref() {
        "listed" => (
            Reply::Listed {
                path: require_field(path, "path must be a string")?,
                total: require_field(total, "n must be an unsigned integer")?,
            },
            None,
        ),
        "rows" => (finalize_rows(line, start, listing, rows, kinds, z)?, None),
        "error" => (
            Reply::Error {
                operation: require_field(operation, "where must be a string")?,
                path: require_field(path, "path must be a string")?,
                message: require_field(message, "msg must be a string")?,
                mode: match mode {
                    Field::Absent => 0,
                    Field::Ok(value) => value,
                    Field::Err(err) => return Err(err.into()),
                },
            },
            None,
        ),
        _ => (Reply::Other, Some(kind)),
    };
    Ok(ReplyEnvelope {
        reply,
        other_kind,
        generation,
        writable,
        changed,
        request,
        folder: FolderFacts {
            identity: folder_dev.zip(folder_ino),
            ..folder
        },
    })
}

fn finalize_rows(
    line: &str,
    start: Field<usize>,
    listing: Field<usize>,
    rows: RowsState,
    kinds: KindsState,
    z: ZState,
) -> Result<Reply, String> {
    let rows_state = match rows {
        RowsState::Span(from, end) => {
            let mut at = from;
            decode_rows(&line[..end], &mut at, 1)?
        }
        other => other,
    };
    if matches!(rows_state, RowsState::Absent | RowsState::NotArray) {
        return Err("rows must be an array".into());
    }
    let start = require_field(start, "start must be an unsigned integer")?;
    let (mut rows, kind_indices) = match rows_state {
        RowsState::Decoded(rows, kind_indices) => (rows, kind_indices),
        RowsState::RowErr(err) => return Err(err),
        RowsState::Absent | RowsState::NotArray | RowsState::Span(_, _) => {
            return Err("rows must be an array".into())
        }
    };
    let kinds = match kinds {
        KindsState::Absent => Vec::new(),
        KindsState::Decoded(kinds) => kinds,
        KindsState::Span(from, end) => {
            let mut at = from;
            decode_kinds(&line[..end], &mut at, 1)?
        }
    };
    if !kinds.is_empty() {
        for (row, &k) in rows.iter_mut().zip(&kind_indices) {
            if let Some(label) = kinds.get(k)
                && !label.is_empty() {
                    row.kind.clone_from(label);
                }
        }
    }
    let z = match z {
        ZState::Span(from, end) => {
            let mut at = from;
            decode_z(&line[..end], &mut at, 1)?
        }
        other => other,
    };
    match z {
        ZState::Empty | ZState::Span(_, _) => {}
        ZState::Invalid => return Err("z must hold [row,bytes] pairs".into()),
        ZState::Pairs(pairs) => {
            for (row, bytes) in pairs {
                if let Some(facts) = row.checked_sub(start).and_then(|at| rows.get_mut(at)) {
                    facts.inline = Some(bytes);
                }
            }
        }
    }
    let listing = require_field(listing, "listing must be an unsigned integer")?;
    Ok(Reply::Rows {
        start,
        rows,
        listing,
    })
}

// Sample input: ["Folder","Text"].
fn decode_kinds(line: &str, at: &mut usize, depth: usize) -> Result<Vec<String>, String> {
    let bytes = line.as_bytes();
    if bytes.get(*at) != Some(&b'[') {
        skip_value(line, at, depth)?;
        return Ok(Vec::new());
    }
    *at = skip_ws(bytes, *at + 1);
    if bytes.get(*at) == Some(&b']') {
        *at += 1;
        return Ok(Vec::new());
    }
    let mut kinds = Vec::new();
    loop {
        *at = skip_ws(bytes, *at);
        if bytes.get(*at) == Some(&b'"') {
            kinds.push(scan_str(line, at)?.into_owned());
        } else {
            skip_value(line, at, depth + 1)?;
            kinds.push(String::new());
        }
        if !step_delim(bytes, at, b']')? {
            return Ok(kinds);
        }
    }
}

// Sample input: [[11,512],[9,1]].
fn decode_z(line: &str, at: &mut usize, depth: usize) -> Result<ZState, String> {
    let bytes = line.as_bytes();
    if bytes.get(*at) != Some(&b'[') {
        skip_value(line, at, depth)?;
        return Ok(ZState::Empty);
    }
    *at = skip_ws(bytes, *at + 1);
    if bytes.get(*at) == Some(&b']') {
        *at += 1;
        return Ok(ZState::Empty);
    }
    let mut pairs = Vec::new();
    let mut bad = false;
    loop {
        *at = skip_ws(bytes, *at);
        if !bad && bytes.get(*at) == Some(&b'[') {
            match decode_z_pair(line, at, depth + 1)? {
                Some(pair) => pairs.push(pair),
                None => bad = true,
            }
        } else {
            skip_value(line, at, depth + 1)?;
            bad = true;
        }
        if !step_delim(bytes, at, b']')? {
            return Ok(if bad {
                ZState::Invalid
            } else {
                ZState::Pairs(pairs)
            });
        }
    }
}

// Sample input: [11,512].
fn decode_z_pair(line: &str, at: &mut usize, depth: usize) -> Result<Option<(usize, u64)>, String> {
    let bytes = line.as_bytes();
    *at = skip_ws(bytes, *at + 1);
    if bytes.get(*at) == Some(&b']') {
        *at += 1;
        return Ok(None);
    }
    let row = read_opt_num(line, at, depth + 1)?.and_then(NumVal::as_usize);
    if !step_delim(bytes, at, b']')? {
        return Ok(None);
    }
    *at = skip_ws(bytes, *at);
    let size = read_opt_num(line, at, depth + 1)?.and_then(NumVal::as_u64);
    if !step_delim(bytes, at, b']')? {
        return Ok(row.zip(size));
    }
    loop {
        *at = skip_ws(bytes, *at);
        skip_value(line, at, depth + 1)?;
        if !step_delim(bytes, at, b']')? {
            return Ok(None);
        }
    }
}
