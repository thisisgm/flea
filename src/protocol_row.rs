//! Streaming row array and row object decoder for backend `rows` replies.

use crate::protocol::scan::{
    expect_colon, expect_literal, scan_number, scan_str, skip_value, skip_ws, step_delim, NumVal,
};
#[path = "protocol_emblems.rs"]
mod emblems;
use crate::protocol::RowFacts;
use crate::ui_logic_plugin_settings::emblems::EmblemPair;
use emblems::decode_emblems;

pub(crate) enum Field<T> {
    Absent,
    Ok(T),
    Err(&'static str),
}

pub(crate) fn require_field<T>(field: Field<T>, missing: &'static str) -> Result<T, String> {
    match field {
        Field::Ok(value) => Ok(value),
        Field::Err(err) => Err(err.into()),
        Field::Absent => Err(missing.into()),
    }
}

pub(crate) enum RowsState {
    Absent,
    Span(usize, usize),
    NotArray,
    RowErr(String),
    Decoded(Vec<RowFacts>, Vec<usize>),
}

struct RowBuilder {
    source: Option<String>,
    depth: Field<usize>,
    open: bool,
    tags: Field<Vec<String>>,
    emblems: Field<EmblemPair>,
    name: Field<String>,
    rule_hidden: bool,
    dir: Field<bool>,
    size: Field<usize>,
    mtime: Field<i64>,
    birth: Field<Option<i64>>,
    mode: Field<u32>,
    icon: Field<String>,
    link: Field<String>,
    real_modes: Field<bool>,
    thumbless: bool,
    kind_index: usize,
}

impl Default for RowBuilder {
    fn default() -> Self {
        Self {
            source: None,
            depth: Field::Absent,
            open: false,
            tags: Field::Absent,
            emblems: Field::Absent,
            name: Field::Absent,
            rule_hidden: false,
            dir: Field::Absent,
            size: Field::Absent,
            mtime: Field::Absent,
            birth: Field::Absent,
            mode: Field::Absent,
            icon: Field::Absent,
            link: Field::Absent,
            real_modes: Field::Absent,
            thumbless: false,
            kind_index: usize::MAX,
        }
    }
}

impl RowBuilder {
    fn finish(self) -> Result<(RowFacts, usize), String> {
        let link = match self.link {
            Field::Absent => None,
            Field::Ok(value) => Some(value),
            Field::Err(err) => return Err(err.into()),
        };
        let real_modes = match self.real_modes {
            Field::Absent => true,
            Field::Ok(value) => value,
            Field::Err(err) => return Err(err.into()),
        };
        let depth = match self.depth {
            Field::Absent => 0,
            Field::Ok(value) => value,
            Field::Err(err) => return Err(err.into()),
        };
        let tags = match self.tags {
            Field::Absent => None,
            Field::Ok(value) => Some(value),
            Field::Err(err) => return Err(err.into()),
        };
        let emblems = match self.emblems {
            Field::Absent => [None, None],
            Field::Ok(value) => value,
            Field::Err(err) => return Err(err.into()),
        };
        let birth = match self.birth {
            Field::Absent => None,
            Field::Ok(value) => value,
            Field::Err(err) => return Err(err.into()),
        };
        let name = require_field(self.name, "n must be a string")?;
        let dir = require_field(self.dir, "d must be a boolean")?;
        let size = require_field(self.size, "s must be an unsigned integer")? as u64;
        let mtime = require_field(self.mtime, "m must be an integer")?;
        let mode = require_field(self.mode, "p must be an unsigned integer")?;
        let icon = require_field(self.icon, "i must be a string")?;
        Ok((
            RowFacts {
                listing_index: None,
                source: self.source,
                depth,
                open: self.open,
                tags,
                emblems,
                name,
                rule_hidden: self.rule_hidden,
                dir,
                size,
                mtime,
                birth,
                mode,
                icon,
                link,
                real_modes,
                thumbless: self.thumbless,
                kind: String::new(),
                inline: None,
            },
            self.kind_index,
        ))
    }
}

// Estimate initial capacity from a typical serialized row size.
const ESTIMATED_ROW_BYTES: usize = 140;
// Give small nonempty replies a few slots without an immediate growth.
const MIN_ROW_CAPACITY: usize = 4;
// Bound speculative allocation when the remaining wire data is large.
const MAX_ROW_CAPACITY: usize = 512;

// Sample input: [{"n":"a.txt","d":false,"s":12,"m":0,"p":33188,"i":"text-plain","k":0}]
pub(crate) fn decode_rows(line: &str, at: &mut usize, depth: usize) -> Result<RowsState, String> {
    let bytes = line.as_bytes();
    if bytes.get(*at) != Some(&b'[') {
        skip_value(line, at, depth)?;
        return Ok(RowsState::NotArray);
    }
    *at = skip_ws(bytes, *at + 1);
    if bytes.get(*at) == Some(&b']') {
        *at += 1;
        return Ok(RowsState::Decoded(Vec::new(), Vec::new()));
    }
    let cap = (bytes.len().saturating_sub(*at) / ESTIMATED_ROW_BYTES)
        .clamp(MIN_ROW_CAPACITY, MAX_ROW_CAPACITY);
    let mut rows = Vec::with_capacity(cap);
    let mut kind_indices = Vec::with_capacity(cap);
    let mut row_err: Option<String> = None;
    loop {
        *at = skip_ws(bytes, *at);
        if row_err.is_none() {
            if bytes.get(*at) == Some(&b'{') {
                match decode_row(line, at, depth + 1)? {
                    Ok((row, k)) => {
                        rows.push(row);
                        kind_indices.push(k);
                    }
                    Err(err) => row_err = Some(err),
                }
            } else {
                skip_value(line, at, depth + 1)?;
                row_err = Some("n must be a string".into());
            }
        } else {
            skip_value(line, at, depth + 1)?;
        }
        if !step_delim(bytes, at, b']')? {
            return Ok(match row_err {
                Some(err) => RowsState::RowErr(err),
                None => RowsState::Decoded(rows, kind_indices),
            });
        }
    }
}

// Sample input: {"n":"a.txt","d":false,"s":12,"m":0,"p":33188,"i":"text-plain","t":true,"k":0}
fn decode_row(
    line: &str,
    at: &mut usize,
    depth: usize,
) -> Result<Result<(RowFacts, usize), String>, String> {
    let bytes = line.as_bytes();
    let mut row = RowBuilder::default();
    *at = skip_ws(bytes, *at + 1);
    if bytes.get(*at) == Some(&b'}') {
        *at += 1;
        return Ok(row.finish());
    }
    let vdepth = depth + 1;
    loop {
        *at = skip_ws(bytes, *at);
        let key = scan_str(line, at)?;
        expect_colon(bytes, at)?;
        match key.as_ref() {
            "n" => row.name = read_string_field(line, at, vdepth, "n must be a string")?,
            "d" => row.dir = read_bool_field(line, at, vdepth, "d must be a boolean")?,
            "s" => row.size = read_usize_field(line, at, vdepth, "s must be an unsigned integer")?,
            "m" => {
                row.mtime = match read_opt_num(line, at, vdepth)?.and_then(NumVal::as_i64) {
                    Some(value) => Field::Ok(value),
                    None => Field::Err("m must be an integer"),
                };
            }
            "b" => {
                row.birth = if bytes.get(*at) == Some(&b'n') {
                    expect_literal(bytes, at, b"null")?;
                    Field::Ok(None)
                } else {
                    match read_opt_num(line, at, vdepth)?.and_then(NumVal::as_i64) {
                        Some(value) => Field::Ok(Some(value)),
                        None => Field::Err("b must be an integer or null"),
                    }
                };
            }
            "p" => {
                row.mode = match read_opt_num(line, at, vdepth)?.and_then(NumVal::as_usize) {
                    Some(value) => match u32::try_from(value) {
                        Ok(mode) => Field::Ok(mode),
                        Err(_) => Field::Err("p must fit a mode"),
                    },
                    None => Field::Err("p must be an unsigned integer"),
                };
            }
            "i" => row.icon = read_string_field(line, at, vdepth, "i must be a string")?,
            "t" => row.thumbless = read_opt_bool(line, at, vdepth)? == Some(false),
            "k" => {
                row.kind_index = read_opt_num(line, at, vdepth)?
                    .and_then(NumVal::as_usize)
                    .unwrap_or(usize::MAX);
            }
            "source" => row.source = read_opt_string(line, at, vdepth)?,
            "l" => row.link = read_string_field(line, at, vdepth, "l must be a string")?,
            "x" => row.real_modes = read_bool_field(line, at, vdepth, "x must be a boolean")?,
            "h" => row.rule_hidden = read_opt_bool(line, at, vdepth)?.unwrap_or(false),
            "depth" => {
                row.depth = read_usize_field(line, at, vdepth, "depth must be an unsigned integer")?
            }
            "open" => row.open = read_opt_bool(line, at, vdepth)?.unwrap_or(false),
            "tg" => row.tags = decode_tags(line, at, vdepth)?,
            "em" => row.emblems = decode_emblems(line, at, vdepth)?,
            _ => skip_value(line, at, vdepth)?,
        }
        if !step_delim(bytes, at, b'}')? {
            return Ok(row.finish());
        }
    }
}

// Sample input: ["Red","Blue"].
fn decode_tags(line: &str, at: &mut usize, depth: usize) -> Result<Field<Vec<String>>, String> {
    let bytes = line.as_bytes();
    if bytes.get(*at) != Some(&b'[') {
        skip_value(line, at, depth)?;
        return Ok(Field::Err("tg must be an array"));
    }
    *at = skip_ws(bytes, *at + 1);
    if bytes.get(*at) == Some(&b']') {
        *at += 1;
        return Ok(Field::Ok(Vec::new()));
    }
    let mut tags = Vec::new();
    let mut bad = false;
    loop {
        *at = skip_ws(bytes, *at);
        if !bad && bytes.get(*at) == Some(&b'"') {
            tags.push(scan_str(line, at)?.into_owned());
        } else {
            skip_value(line, at, depth + 1)?;
            bad = true;
        }
        if !step_delim(bytes, at, b']')? {
            return Ok(if bad {
                Field::Err("tg names must be strings")
            } else {
                Field::Ok(tags)
            });
        }
    }
}

pub(crate) fn read_opt_string(
    line: &str,
    at: &mut usize,
    depth: usize,
) -> Result<Option<String>, String> {
    if line.as_bytes().get(*at) == Some(&b'"') {
        Ok(Some(scan_str(line, at)?.into_owned()))
    } else {
        skip_value(line, at, depth)?;
        Ok(None)
    }
}

pub(crate) fn read_string_field(
    line: &str,
    at: &mut usize,
    depth: usize,
    err: &'static str,
) -> Result<Field<String>, String> {
    Ok(match read_opt_string(line, at, depth)? {
        Some(value) => Field::Ok(value),
        None => Field::Err(err),
    })
}

pub(crate) fn read_opt_bool(
    line: &str,
    at: &mut usize,
    depth: usize,
) -> Result<Option<bool>, String> {
    let bytes = line.as_bytes();
    match bytes.get(*at) {
        Some(b't') => {
            expect_literal(bytes, at, b"true")?;
            Ok(Some(true))
        }
        Some(b'f') => {
            expect_literal(bytes, at, b"false")?;
            Ok(Some(false))
        }
        _ => {
            skip_value(line, at, depth)?;
            Ok(None)
        }
    }
}

pub(crate) fn read_bool_field(
    line: &str,
    at: &mut usize,
    depth: usize,
    err: &'static str,
) -> Result<Field<bool>, String> {
    Ok(match read_opt_bool(line, at, depth)? {
        Some(value) => Field::Ok(value),
        None => Field::Err(err),
    })
}

pub(crate) fn read_opt_num(
    line: &str,
    at: &mut usize,
    depth: usize,
) -> Result<Option<NumVal>, String> {
    if matches!(line.as_bytes().get(*at), Some(b'-' | b'0'..=b'9')) {
        Ok(Some(scan_number(line, at)?))
    } else {
        skip_value(line, at, depth)?;
        Ok(None)
    }
}

pub(crate) fn read_usize_field(
    line: &str,
    at: &mut usize,
    depth: usize,
    err: &'static str,
) -> Result<Field<usize>, String> {
    Ok(
        match read_opt_num(line, at, depth)?.and_then(NumVal::as_usize) {
            Some(value) => Field::Ok(value),
            None => Field::Err(err),
        },
    )
}
