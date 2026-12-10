//! Zero-allocation JSON byte-slice scanning primitives for protocol replies.

use crate::jsondoc::MAX_DEPTH;
use std::borrow::Cow;

// An integer of up to 308 decimal digits fits in finite f64.
const FINITE_DECIMAL_DIGITS: usize = 308;

#[derive(Clone, Copy, Debug)]
pub(crate) enum NumVal {
    Unsigned(u64),
    Negative(i64),
    Other,
}

impl NumVal {
    #[inline]
    pub(crate) fn as_usize(self) -> Option<usize> {
        match self {
            Self::Unsigned(v) => usize::try_from(v).ok(),
            _ => None,
        }
    }
    #[inline]
    pub(crate) fn as_u64(self) -> Option<u64> {
        match self {
            Self::Unsigned(v) => Some(v),
            _ => None,
        }
    }
    #[inline]
    pub(crate) fn as_u32(self) -> Option<u32> {
        match self {
            Self::Unsigned(v) => u32::try_from(v).ok(),
            _ => None,
        }
    }
    #[inline]
    pub(crate) fn as_i64(self) -> Option<i64> {
        match self {
            Self::Unsigned(v) => i64::try_from(v).ok(),
            Self::Negative(v) => Some(v),
            Self::Other => None,
        }
    }
}

#[inline]
pub(crate) fn skip_ws(bytes: &[u8], mut at: usize) -> usize {
    while bytes
        .get(at)
        .is_some_and(|&b| matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
    {
        at += 1;
    }
    at
}

#[inline]
pub(crate) fn expect_colon(bytes: &[u8], at: &mut usize) -> Result<(), String> {
    *at = skip_ws(bytes, *at);
    if bytes.get(*at) != Some(&b':') {
        return Err(format!("a colon was expected at byte {}", *at));
    }
    *at = skip_ws(bytes, *at + 1);
    Ok(())
}

#[inline]
pub(crate) fn step_delim(bytes: &[u8], at: &mut usize, close: u8) -> Result<bool, String> {
    *at = skip_ws(bytes, *at);
    match bytes.get(*at) {
        Some(b',') => {
            *at += 1;
            Ok(true)
        }
        Some(&b) if b == close => {
            *at += 1;
            Ok(false)
        }
        _ => {
            let kind = if close == b'}' { "brace" } else { "bracket" };
            Err(format!(
                "a comma or a closing {kind} was expected at byte {}",
                *at
            ))
        }
    }
}

#[inline]
pub(crate) fn expect_literal(bytes: &[u8], at: &mut usize, word: &[u8]) -> Result<(), String> {
    if bytes.get(*at..).is_some_and(|rest| rest.starts_with(word)) {
        *at += word.len();
        return Ok(());
    }
    let name = std::str::from_utf8(word).unwrap_or("literal");
    Err(format!("{name} expected at byte {}", *at))
}

// Sample input: "file_001.txt" or "a\nb\"c\u00e9" (quotes included).
pub(crate) fn scan_str<'a>(text: &'a str, at: &mut usize) -> Result<Cow<'a, str>, String> {
    let bytes = text.as_bytes();
    if bytes.get(*at) != Some(&b'"') {
        return Err(format!("a string was expected at byte {}", *at));
    }
    let opened = *at;
    *at += 1;
    let start = *at;
    while *at < bytes.len() {
        let b = bytes[*at];
        if b == b'"' {
            let borrowed = &text[start..*at];
            *at += 1;
            return Ok(Cow::Borrowed(borrowed));
        }
        if b == b'\\' {
            return scan_str_escaped(text, at, opened, start);
        }
        if b < 0x20 {
            return Err(format!("an unescaped control byte at {}", *at));
        }
        *at += 1;
    }
    Err(format!(
        "a string opened at byte {} ran to the end of the document",
        opened
    ))
}

fn scan_str_escaped<'a>(
    text: &'a str,
    at: &mut usize,
    opened: usize,
    start: usize,
) -> Result<Cow<'a, str>, String> {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity((*at - start) + 16);
    out.push_str(&text[start..*at]);
    loop {
        *at += 1;
        out.push(unescape_char(bytes, at)?);
        let run = *at;
        while *at < bytes.len() {
            let b = bytes[*at];
            if b == b'"' {
                out.push_str(&text[run..*at]);
                *at += 1;
                return Ok(Cow::Owned(out));
            }
            if b == b'\\' {
                out.push_str(&text[run..*at]);
                break;
            }
            if b < 0x20 {
                return Err(format!("an unescaped control byte at {}", *at));
            }
            *at += 1;
        }
        if *at >= bytes.len() {
            return Err(format!(
                "a string opened at byte {} ran to the end of the document",
                opened
            ));
        }
    }
}

// Sample input: "any valid JSON string including \u00e9 and \"quotes\"".
pub(crate) fn skip_string(bytes: &[u8], at: &mut usize) -> Result<(), String> {
    if bytes.get(*at) != Some(&b'"') {
        return Err(format!("a string was expected at byte {}", *at));
    }
    let opened = *at;
    *at += 1;
    while *at < bytes.len() {
        let b = bytes[*at];
        if b == b'"' {
            *at += 1;
            return Ok(());
        }
        if b == b'\\' {
            *at += 1;
            unescape_char(bytes, at)?;
            continue;
        }
        if b < 0x20 {
            return Err(format!("an unescaped control byte at {}", *at));
        }
        *at += 1;
    }
    Err(format!(
        "a string opened at byte {} ran to the end of the document",
        opened
    ))
}

// Sample input: 0, -3, 33188, 1.5e-3, -9223372036854775808.
pub(crate) fn scan_number(text: &str, at: &mut usize) -> Result<NumVal, String> {
    let start = *at;
    let bytes = text.as_bytes();
    let neg = bytes.get(*at) == Some(&b'-');
    if neg {
        *at += 1;
    }
    let int_start = *at;
    let mut acc: u64 = 0;
    let mut overflow = false;
    while let Some(&b) = bytes.get(*at) {
        if !b.is_ascii_digit() {
            break;
        }
        if !overflow {
            match acc
                .checked_mul(10)
                .and_then(|v| v.checked_add(u64::from(b - b'0')))
            {
                Some(v) => acc = v,
                None => overflow = true,
            }
        }
        *at += 1;
    }
    let int_len = *at - int_start;
    if int_len == 0 || (int_len > 1 && bytes[int_start] == b'0') {
        return Err(format!("a value that is not JSON at byte {}", start));
    }
    let has_frac = scan_fraction(bytes, at, start)?;
    let has_exp = scan_exponent(bytes, at, start)?;
    if matches!(
        bytes.get(*at),
        Some(b'.' | b'e' | b'E' | b'+' | b'-' | b'0'..=b'9')
    ) {
        return Err(format!("a value that is not JSON at byte {}", start));
    }
    if has_exp || (*at - start) > FINITE_DECIMAL_DIGITS {
        match text[start..*at].parse::<f64>() {
            Ok(n) if n.is_finite() => {}
            _ => return Err(format!("a value that is not JSON at byte {}", start)),
        }
    }
    if has_frac || has_exp || overflow {
        return Ok(NumVal::Other);
    }
    if neg {
        let min_mag = (i64::MAX as u64) + 1;
        if acc <= i64::MAX as u64 {
            Ok(NumVal::Negative(-(acc as i64)))
        } else if acc == min_mag {
            Ok(NumVal::Negative(i64::MIN))
        } else {
            Ok(NumVal::Other)
        }
    } else {
        Ok(NumVal::Unsigned(acc))
    }
}

fn advance_digits(bytes: &[u8], at: &mut usize, start: usize) -> Result<(), String> {
    let begin = *at;
    while bytes.get(*at).is_some_and(u8::is_ascii_digit) {
        *at += 1;
    }
    if *at == begin {
        return Err(format!("a value that is not JSON at byte {}", start));
    }
    Ok(())
}

fn scan_fraction(bytes: &[u8], at: &mut usize, start: usize) -> Result<bool, String> {
    if bytes.get(*at) != Some(&b'.') {
        return Ok(false);
    }
    *at += 1;
    advance_digits(bytes, at, start)?;
    Ok(true)
}

fn scan_exponent(bytes: &[u8], at: &mut usize, start: usize) -> Result<bool, String> {
    if !matches!(bytes.get(*at), Some(b'e' | b'E')) {
        return Ok(false);
    }
    *at += 1;
    if matches!(bytes.get(*at), Some(b'+' | b'-')) {
        *at += 1;
    }
    advance_digits(bytes, at, start)?;
    Ok(true)
}

// Sample input: true, false, null, 123, "x", [1,{"a":true}], {"k":[2]}.
pub(crate) fn skip_value(text: &str, at: &mut usize, depth: usize) -> Result<(), String> {
    if depth >= MAX_DEPTH {
        return Err(format!("nested past {} levels at byte {}", MAX_DEPTH, *at));
    }
    let bytes = text.as_bytes();
    match bytes.get(*at) {
        None => Err(format!("the document ended before a value at byte {}", *at)),
        Some(b'{') => skip_object(text, at, depth),
        Some(b'[') => skip_array(text, at, depth),
        Some(b'"') => skip_string(bytes, at),
        Some(b't') => expect_literal(bytes, at, b"true"),
        Some(b'f') => expect_literal(bytes, at, b"false"),
        Some(b'n') => expect_literal(bytes, at, b"null"),
        Some(_) => scan_number(text, at).map(drop),
    }
}

fn skip_object(text: &str, at: &mut usize, depth: usize) -> Result<(), String> {
    let bytes = text.as_bytes();
    *at = skip_ws(bytes, *at + 1);
    if bytes.get(*at) == Some(&b'}') {
        *at += 1;
        return Ok(());
    }
    loop {
        *at = skip_ws(bytes, *at);
        skip_string(bytes, at)?;
        expect_colon(bytes, at)?;
        skip_value(text, at, depth + 1)?;
        if !step_delim(bytes, at, b'}')? {
            return Ok(());
        }
    }
}

fn skip_array(text: &str, at: &mut usize, depth: usize) -> Result<(), String> {
    let bytes = text.as_bytes();
    *at = skip_ws(bytes, *at + 1);
    if bytes.get(*at) == Some(&b']') {
        *at += 1;
        return Ok(());
    }
    loop {
        *at = skip_ws(bytes, *at);
        skip_value(text, at, depth + 1)?;
        if !step_delim(bytes, at, b']')? {
            return Ok(());
        }
    }
}

// Sample input: n after the backslash in \n.
fn unescape_char(bytes: &[u8], at: &mut usize) -> Result<char, String> {
    let Some(&code) = bytes.get(*at) else {
        return Err(format!("an escape ran off the end at byte {}", *at));
    };
    *at += 1;
    if code == b'u' {
        return decode_u_escape(bytes, at);
    }
    let decoded = match code {
        b'"' | b'\\' | b'/' => code as char,
        b'n' => '\n',
        b'r' => '\r',
        b't' => '\t',
        b'b' => '\u{8}',
        b'f' => '\u{c}',
        _ => return Err(format!("an unknown escape at byte {}", *at - 1)),
    };
    Ok(decoded)
}

// Sample input: D83D\uDE00 after the first \u.
fn decode_u_escape(bytes: &[u8], at: &mut usize) -> Result<char, String> {
    let code = read_hex4(bytes, at)?;
    if (0xd800..=0xdbff).contains(&code)
        && bytes.get(*at) == Some(&b'\\')
        && bytes.get(*at + 1) == Some(&b'u')
    {
        let mut next = *at + 2;
        if let Ok(low) = read_hex4(bytes, &mut next) {
            if (0xdc00..=0xdfff).contains(&low) {
                *at = next;
                let scalar = 0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00);
                return Ok(char::from_u32(scalar).unwrap_or(char::REPLACEMENT_CHARACTER));
            }
        }
    }
    Ok(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER))
}

// Sample input: 0041.
fn read_hex4(bytes: &[u8], at: &mut usize) -> Result<u32, String> {
    let Some(quad) = bytes.get(*at..*at + 4) else {
        return Err(format!("a short \\u escape at byte {}", *at));
    };
    let mut acc = 0u32;
    for &b in quad {
        let nibble = match b {
            b'0'..=b'9' => u32::from(b - b'0'),
            b'a'..=b'f' => u32::from(b - b'a' + 10),
            b'A'..=b'F' => u32::from(b - b'A' + 10),
            _ => return Err(format!("a \\u escape that is not hex at byte {}", *at)),
        };
        acc = (acc << 4) | nibble;
    }
    *at += 4;
    Ok(acc)
}
