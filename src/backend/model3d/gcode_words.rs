use super::{BTreeMap, Result};

// Sample input: G1 X10.5 Y-2 E0.3 F1200 (move)*42.
pub(super) fn words(source: &str) -> Result<BTreeMap<u8, f64>> {
    let source = source.split('*').next().unwrap_or("");
    let bytes = source.as_bytes();
    let mut at = 0;
    let mut out = BTreeMap::new();
    while at < bytes.len() {
        if bytes[at].is_ascii_whitespace() {
            at += 1;
            continue;
        }
        if bytes[at] == b'(' {
            at += bytes[at..]
                .iter()
                .position(|&v| v == b')')
                .ok_or("truncated G-code comment")?
                + 1;
            continue;
        }
        let key = bytes[at].to_ascii_uppercase();
        if !key.is_ascii_alphabetic() {
            return Err("invalid G-code word".into());
        }
        at += 1;
        while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
            at += 1
        }
        let begin = at;
        if matches!(bytes.get(at), Some(b'+' | b'-')) {
            at += 1
        }
        while bytes
            .get(at)
            .is_some_and(|b| b.is_ascii_digit() || *b == b'.')
        {
            at += 1
        }
        if at == begin {
            return Err("G-code word has no value".into());
        }
        let value = super::super::super::number(&source[begin..at])?;
        if out.insert(key, value).is_some() {
            return Err("duplicate G-code word".into());
        }
    }
    Ok(out)
}

// Sample input: N42 G1 X10*52.
pub(super) fn command_source(source: &str) -> Result<&str> {
    let source = source.split('*').next().unwrap_or("").trim();
    if !source.starts_with(['N', 'n']) {
        return Ok(source);
    }
    let source = source[1..].trim_start();
    let end = source.bytes().take_while(u8::is_ascii_digit).count();
    if end == 0 {
        return Err("invalid G-code line number".into());
    }
    super::super::super::number(&source[..end])?;
    Ok(source[end..].trim_start())
}
