// Top-level "redo" JSON slice extraction for lock-free Capture without parsing the "undo" stack.
use crate::jsondoc::{parse, Json};
use crate::jsonstring::parse_string;

const CANONICAL_REDO_MARKER: &str = "\n  \"redo\": ";

fn skip_space(bytes: &[u8], mut at: usize) -> usize {
    while at < bytes.len() && matches!(bytes[at], b' ' | b'\t' | b'\n' | b'\r') {
        at += 1;
    }
    at
}

fn skip_string(bytes: &[u8], at: &mut usize) -> Option<()> {
    if bytes.get(*at) != Some(&b'"') {
        return None;
    }
    *at += 1;
    while *at < bytes.len() {
        let hit = memchr::memchr2(b'"', b'\\', &bytes[*at..])?;
        *at += hit;
        if bytes[*at] == b'"' {
            *at += 1;
            return Some(());
        }
        *at = (*at).checked_add(2)?;
    }
    None
}

// Skips one JSON value without allocating any AST nodes or strings.
fn skip_json_value(bytes: &[u8], at: &mut usize) -> Option<()> {
    match bytes.get(*at)? {
        b'"' => skip_string(bytes, at),
        b'{' | b'[' => {
            let mut depth = 1usize;
            *at += 1;
            while *at < bytes.len() && depth > 0 {
                match bytes[*at] {
                    b'"' => skip_string(bytes, at)?,
                    b'{' | b'[' => {
                        depth += 1;
                        *at += 1;
                    }
                    b'}' | b']' => {
                        depth -= 1;
                        *at += 1;
                    }
                    _ => *at += 1,
                }
            }
            (depth == 0).then_some(())
        }
        _ => {
            let start = *at;
            while *at < bytes.len()
                && !matches!(
                    bytes[*at],
                    b',' | b'}' | b']' | b' ' | b'\t' | b'\n' | b'\r'
                )
            {
                *at += 1;
            }
            (*at > start).then_some(())
        }
    }
}

// Extracts ONLY the top-level `"redo"` value slice without parsing `"undo"` into Json values.
fn scan_top_level_redo(text: &str) -> Option<&str> {
    let bytes = text.as_bytes();
    let mut at = skip_space(bytes, 0);
    if bytes.get(at) != Some(&b'{') {
        return None;
    }
    at += 1;
    let mut found: Option<&str> = None;
    loop {
        at = skip_space(bytes, at);
        if bytes.get(at) == Some(&b'}') {
            return found;
        }
        let key = parse_string(bytes, &mut at).ok()?;
        at = skip_space(bytes, at);
        if bytes.get(at) != Some(&b':') {
            return None;
        }
        at = skip_space(bytes, at + 1);
        let val_start = at;
        skip_json_value(bytes, &mut at)?;
        if key == "redo" {
            found = Some(&text[val_start..at]);
        }
        at = skip_space(bytes, at);
        match bytes.get(at) {
            Some(b',') => at += 1,
            Some(b'}') => return found,
            _ => return None,
        }
    }
}

pub(super) fn find_redo_slice(text: &str) -> Option<&str> {
    if text.ends_with("\"redo\": []\n}\n") {
        return Some("[]");
    }
    if text.starts_with("{\n  \"v\": ")
        && text.ends_with("\n}\n")
        && let Some(pos) = text.rfind(CANONICAL_REDO_MARKER)
    {
        let slice = &text[pos + CANONICAL_REDO_MARKER.len()..text.len() - "\n}\n".len()];
        if slice.starts_with('[') && slice.ends_with(']') {
            return Some(slice);
        }
    }
    scan_top_level_redo(text)
}

pub(super) fn parse_redo_array(text: &str) -> Option<Vec<Json>> {
    let slice = find_redo_slice(text)?;
    if slice == "[]" {
        return Some(Vec::new());
    }
    #[cfg(test)]
    crate::backend::undoprobe::capture_decode(slice.len());
    if let Ok(Json::Arr(items)) = parse(slice) {
        return Some(items);
    }
    let fallback = scan_top_level_redo(text)?;
    if fallback == slice || fallback == "[]" {
        return (fallback == "[]").then(Vec::new);
    }
    #[cfg(test)]
    crate::backend::undoprobe::capture_decode(fallback.len());
    match parse(fallback).ok()? {
        Json::Arr(items) => Some(items),
        _ => None,
    }
}
