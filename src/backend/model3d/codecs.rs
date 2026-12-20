use super::{Result, MAX_EXPANDED};

pub(crate) use flea::inflate::{crc32, inflate};

pub(super) fn heatshrink(bytes: &[u8], expected: usize, window: usize) -> Result<Vec<u8>> {
    if expected > MAX_EXPANDED { return Err("heatshrink output exceeds its bound".into()) }
    let mut at = 0;
    let mut read = |count: usize| -> Result<usize> {
        if at + count > bytes.len()*8 { return Err("truncated heatshrink stream".into()) }
        let mut value = 0;
        for _ in 0..count { value = value*2 + usize::from((bytes[at/8] >> (7-at%8)) & 1); at += 1 }
        Ok(value)
    };
    let mut out = Vec::new();
    while out.len() < expected {
        if read(1)? == 1 { out.push(read(8)? as u8) }
        else {
            let distance = read(window)? + 1;
            let length = read(4)? + 1;
            if length > expected-out.len() { return Err("heatshrink output exceeds declared size".into()) }
            for _ in 0..length { out.push(if distance > out.len() { 0 } else { out[out.len()-distance] }) }
        }
    }
    if bytes.len()*8 - at >= 8 { return Err("trailing heatshrink bytes".into()) }
    Ok(out)
}

// Sample input: SGVsbG8= decodes to the five bytes Hello.
pub(super) fn base64(source: &str) -> Result<Vec<u8>> {
    base64_bounded(source, super::MAX_THUMBNAIL)
}

// Sample input: source="SGVsbG8=", max_out=256 decodes to b"Hello".
pub(in crate::backend) fn base64_bounded(source: &str, max_out: usize) -> Result<Vec<u8>> {
    if source.len() > max_out.saturating_mul(2) { return Err("encoded stream exceeds its bound".into()) }
    let mut out = Vec::new();
    let (mut acc,mut bits,mut padding) = (0u32,0,0);
    for b in source.bytes().filter(|b| !b.is_ascii_whitespace()) {
        if b == b'=' { padding += 1; if padding > 2 { return Err("invalid base64 padding".into()) } continue }
        if padding != 0 { return Err("base64 data follows padding".into()) }
        let n = match b { b'A'..=b'Z' => b-b'A', b'a'..=b'z' => b-b'a'+26, b'0'..=b'9' => b-b'0'+52, b'+' => 62, b'/' => 63, _ => return Err("invalid base64".into()) };
        acc = (acc << 6) | u32::from(n);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            if out.len() >= max_out { return Err("decoded stream exceeds its bound".into()) }
            out.push((acc >> bits) as u8);
        }
    }
    if !matches!((bits,padding), (0,0) | (2,1) | (4,2)) || acc & ((1 << bits)-1) != 0 { return Err("truncated base64".into()) }
    Ok(out)
}
