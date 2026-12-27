//! Row-size pairs carried in a `rows` reply's optional `z` field.
use crate::protocol::row::read_opt_num;
use crate::protocol::scan::{skip_value, skip_ws, step_delim, NumVal};

pub(super) enum ZState {
    Empty,
    Span(usize, usize),
    Invalid,
    Pairs(Vec<(usize, u64)>),
}

// Sample input: [[11,512],[9,1]].
pub(super) fn decode_z(line: &str, at: &mut usize, depth: usize) -> Result<ZState, String> {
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
