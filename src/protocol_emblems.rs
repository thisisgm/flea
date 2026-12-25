use super::Field;
use crate::protocol::scan::{scan_str, skip_value, skip_ws, step_delim};
use crate::ui_logic_plugin_settings::emblems::{push_pair, Emblem, EmblemPair};

// Sample input: ["synced","shared"].
pub(crate) fn decode_emblems(
    line: &str,
    at: &mut usize,
    depth: usize,
) -> Result<Field<EmblemPair>, String> {
    let bytes = line.as_bytes();
    if bytes.get(*at) != Some(&b'[') {
        skip_value(line, at, depth)?;
        return Ok(Field::Err("em must be an array"));
    }
    *at = skip_ws(bytes, *at + 1);
    if bytes.get(*at) == Some(&b']') {
        *at += 1;
        return Ok(Field::Ok([None, None]));
    }
    let mut pair = [None, None];
    let mut bad = false;
    loop {
        *at = skip_ws(bytes, *at);
        if bytes.get(*at) == Some(&b'"') {
            let word = scan_str(line, at)?;
            if !bad && let Some(emblem) = Emblem::from_word(&word) {
                push_pair(&mut pair, emblem);
            }
        } else {
            skip_value(line, at, depth + 1)?;
            bad = true;
        }
        if !step_delim(bytes, at, b']')? {
            return Ok(if bad {
                Field::Err("em must be strings")
            } else {
                Field::Ok(pair)
            });
        }
    }
}
