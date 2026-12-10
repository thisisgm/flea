//! Secret redaction and untrusted text sanitization for Tier 0 read surfaces.
use flea::jsondoc::Json;

pub const REDACTED: &str = "[redacted]";

const SECRET_SUBSTRINGS: [&str; 8] = [
    "password",
    "passphrase",
    "passcode",
    "secret",
    "token",
    "credential",
    "recoverykey",
    "privatekey",
];

const SECRET_EXACT: [&str; 4] = ["pin", "unlockkey", "apikey", "auth"];

pub fn redact_secret(_value: &str) -> &'static str {
    REDACTED
}

// Sample input: "passphrase", "networkPassword", "recoveryKey", "pin".
pub fn is_secret_key(key: &str) -> bool {
    let lower: String = key
        .chars()
        .filter(|ch| !matches!(ch, '_' | '-'))
        .flat_map(char::to_lowercase)
        .collect();
    if SECRET_EXACT.iter().any(|&exact| lower == exact) {
        return true;
    }
    SECRET_SUBSTRINGS.iter().any(|&part| lower.contains(part))
}

fn is_bidi_control(ch: char) -> bool {
    matches!(
        ch,
        '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
    )
}

fn is_c0_or_c1_control(ch: char) -> bool {
    matches!(ch, '\u{0000}'..='\u{001f}' | '\u{007f}'..='\u{009f}')
}

/// Removes hidden controls and flattens separators in untrusted single-line text.
pub fn sanitize_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        if is_bidi_control(ch) || matches!(ch, '\u{200b}'..='\u{200d}' | '\u{2060}' | '\u{feff}') {
            continue;
        }
        if matches!(ch, '\n' | '\r' | '\t' | '\u{2028}' | '\u{2029}') {
            out.push(' ');
            continue;
        }
        if is_c0_or_c1_control(ch) {
            continue;
        }
        out.push(ch);
    }
    out
}

/// Sanitizes untrusted multiline preview text (preserving newlines/tabs) and caps its length.
pub fn sanitize_excerpt(input: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let mut out = String::with_capacity(input.len().min(max_chars));
    let mut count = 0usize;
    for ch in input.chars() {
        if count >= max_chars {
            break;
        }
        if is_bidi_control(ch) {
            continue;
        }
        if is_c0_or_c1_control(ch) && !matches!(ch, '\n' | '\t') {
            continue;
        }
        out.push(ch);
        count += 1;
    }
    out
}

/// Defense-in-depth pass ensuring no secret-named JSON field can leak raw text.
pub fn redact_json_secrets(value: Json) -> Json {
    match value {
        Json::Obj(fields) => Json::Obj(
            fields
                .into_iter()
                .map(|(key, val)| {
                    if is_secret_key(&key) {
                        let replaced = match val {
                            Json::Null => Json::Null,
                            _ => Json::Str(REDACTED.into()),
                        };
                        (key, replaced)
                    } else {
                        (key, redact_json_secrets(val))
                    }
                })
                .collect(),
        ),
        Json::Arr(items) => Json::Arr(items.into_iter().map(redact_json_secrets).collect()),
        other => other,
    }
}
