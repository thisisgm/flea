#[cfg(test)]
use super::cost;
use super::{Json, MAX_DEPTH};
use crate::jsonstring::parse_string;
use std::collections::HashMap;

#[cfg(test)]
type ObjectName = cost::Name;
#[cfg(not(test))]
type ObjectName = String;

// Up to this many members a name is found by looking at each; a wider object is indexed.
const INDEXED_MEMBERS: usize = 16;

// Sample input: {"call":["flea","path"]}, with call reported as a root key.
pub(crate) fn parse_with_root_keys(
    bytes: &[u8],
    mut visit: impl FnMut(&str),
) -> Result<Json, String> {
    let mut at = skip_space(bytes, 0);
    let value = if bytes.get(at) == Some(&b'{') {
        parse_object(bytes, &mut at, 0, &mut visit)?
    } else {
        parse_value(bytes, &mut at, 0)?
    };
    at = skip_space(bytes, at);
    if at != bytes.len() {
        return Err(format!("trailing text at byte {}", at));
    }
    Ok(value)
}

fn skip_space(bytes: &[u8], mut at: usize) -> usize {
    while at < bytes.len() && matches!(bytes[at], b' ' | b'\t' | b'\n' | b'\r') {
        at += 1;
    }
    at
}

fn parse_value(bytes: &[u8], at: &mut usize, depth: usize) -> Result<Json, String> {
    if depth >= MAX_DEPTH {
        return Err(format!("nested past {} levels at byte {}", MAX_DEPTH, at));
    }
    match bytes.get(*at) {
        None => Err(format!("the document ended before a value at byte {}", at)),
        Some(b'{') => parse_object(bytes, at, depth, &mut |_| {}),
        Some(b'[') => parse_array(bytes, at, depth),
        Some(b'"') => parse_string(bytes, at).map(Json::Str),
        Some(b't') => literal(bytes, at, "true", Json::Bool(true)),
        Some(b'f') => literal(bytes, at, "false", Json::Bool(false)),
        Some(b'n') => literal(bytes, at, "null", Json::Null),
        Some(_) => parse_number(bytes, at),
    }
}

fn literal(bytes: &[u8], at: &mut usize, word: &str, value: Json) -> Result<Json, String> {
    if bytes[*at..].starts_with(word.as_bytes()) {
        *at += word.len();
        return Ok(value);
    }
    Err(format!("{} expected at byte {}", word, at))
}

type Slot = Option<(ObjectName, Json)>;

fn index(slots: &[Slot], named: &mut HashMap<ObjectName, usize>) {
    for (at, slot) in slots.iter().enumerate() {
        if let Some((name, _)) = slot {
            named.insert(name.clone(), at);
        }
    }
}

fn parse_object(
    bytes: &[u8],
    at: &mut usize,
    depth: usize,
    visit: &mut impl FnMut(&str),
) -> Result<Json, String> {
    *at += 1;
    // A hashed name-to-slot index keeps a wide or duplicate-heavy object linear; an emptied slot is a replaced name.
    let mut slots: Vec<Slot> = Vec::new();
    let mut named: HashMap<ObjectName, usize> = HashMap::new();
    *at = skip_space(bytes, *at);
    if bytes.get(*at) == Some(&b'}') {
        *at += 1;
        return Ok(Json::Obj(Vec::new()));
    }
    loop {
        *at = skip_space(bytes, *at);
        let key = parse_string(bytes, at)?;
        visit(&key);
        #[cfg(test)]
        let key = cost::Name::from(key);
        *at = skip_space(bytes, *at);
        if bytes.get(*at) != Some(&b':') {
            return Err(format!("a colon was expected at byte {}", at));
        }
        *at += 1;
        *at = skip_space(bytes, *at);
        let value = parse_value(bytes, at, depth + 1)?;
        // A repeated name is the later one's, the same reading every JSON parser takes.
        let earlier = if slots.len() < INDEXED_MEMBERS {
            slots
                .iter()
                .position(|slot| slot.as_ref().is_some_and(|(known, _)| *known == key))
        } else {
            if named.is_empty() {
                index(&slots, &mut named);
            }
            named.insert(key.clone(), slots.len())
        };
        if let Some(earlier) = earlier {
            slots[earlier] = None;
        }
        slots.push(Some((key, value)));
        *at = skip_space(bytes, *at);
        match bytes.get(*at) {
            Some(b',') => *at += 1,
            Some(b'}') => {
                *at += 1;
                let pairs = slots.into_iter().flatten();
                #[cfg(test)]
                let pairs = pairs.map(|(key, value)| (String::from(key), value));
                return Ok(Json::Obj(pairs.collect()));
            }
            _ => {
                return Err(format!(
                    "a comma or a closing brace was expected at byte {}",
                    at
                ))
            }
        }
    }
}

fn parse_array(bytes: &[u8], at: &mut usize, depth: usize) -> Result<Json, String> {
    *at += 1;
    let mut items: Vec<Json> = Vec::new();
    *at = skip_space(bytes, *at);
    if bytes.get(*at) == Some(&b']') {
        *at += 1;
        return Ok(Json::Arr(items));
    }
    loop {
        *at = skip_space(bytes, *at);
        items.push(parse_value(bytes, at, depth + 1)?);
        *at = skip_space(bytes, *at);
        match bytes.get(*at) {
            Some(b',') => *at += 1,
            Some(b']') => {
                *at += 1;
                return Ok(Json::Arr(items));
            }
            _ => {
                return Err(format!(
                    "a comma or a closing bracket was expected at byte {}",
                    at
                ))
            }
        }
    }
}

// Sample input: -12, 0, 192, 1.0, 1.5e-3; the literal is kept as written, and checked for JSON's
// own shape and a finite value rather than rewritten into a canonical one.
fn parse_number(bytes: &[u8], at: &mut usize) -> Result<Json, String> {
    let start = *at;
    while let Some(&b) = bytes.get(*at) {
        if b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.' | b'e' | b'E') {
            *at += 1;
            continue;
        }
        break;
    }
    let text = std::str::from_utf8(&bytes[start..*at])
        .map_err(|_| format!("a number that is not UTF-8 at byte {}", start))?;
    // Rust's own f64 parse takes a leading plus, a leading zero, a bare fraction and a trailing dot
    // where JSON takes none of them, and the literal is written back verbatim, so one accepted here
    // would put a value in the file that this cannot read again.
    if !is_json_number(text) {
        return Err(format!("a value that is not JSON at byte {}", start));
    }
    // The shape is JSON's and the parse is the magnitude: 1e400 is a JSON number and no finite f64.
    match text.parse::<f64>() {
        Ok(n) if n.is_finite() => Ok(Json::Num(text.to_string())),
        _ => Err(format!("a value that is not JSON at byte {}", start)),
    }
}

// JSON's whole number grammar: -? (0 | [1-9][0-9]*) (. [0-9]+)? ([eE] [+-]? [0-9]+)? and nothing else.
fn is_json_number(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut at = if bytes.first() == Some(&b'-') { 1 } else { 0 };
    let int_end = digit_run(bytes, at);
    // A leading zero is a whole integer part on its own, so 0192 is Rust's 192 and is not JSON at all.
    if int_end == at || (int_end > at + 1 && bytes[at] == b'0') {
        return false;
    }
    at = int_end;
    if bytes.get(at) == Some(&b'.') {
        let frac_end = digit_run(bytes, at + 1);
        if frac_end == at + 1 {
            return false;
        }
        at = frac_end;
    }
    if !matches!(bytes.get(at), Some(b'e' | b'E')) {
        return at == bytes.len();
    }
    at += 1;
    if matches!(bytes.get(at), Some(b'+' | b'-')) {
        at += 1;
    }
    let exp_end = digit_run(bytes, at);
    exp_end > at && exp_end == bytes.len()
}

// The end of the run of ASCII digits at `at`, which is `at` itself when there is no digit there.
fn digit_run(bytes: &[u8], mut at: usize) -> usize {
    while bytes.get(at).is_some_and(u8::is_ascii_digit) {
        at += 1;
    }
    at
}
