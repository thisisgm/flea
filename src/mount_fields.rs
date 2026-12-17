use std::{ffi::OsString, os::unix::ffi::OsStringExt, path::PathBuf};

// Sample: "24 1 8:1 / /mnt/data rw - ext4 /dev/sda1 rw" yields /mnt/data, ext4, 8:1 and /dev/sda1.
pub(crate) fn parse_line(line: &str) -> Option<(PathBuf, String, String, String)> {
    let fields: Vec<&str> = line.split_whitespace().collect();
    let split = fields.iter().position(|field| *field == "-")?;
    if fields.len() <= split + 2 || fields.len() < 5 {
        return None;
    }
    Some((
        PathBuf::from(OsString::from_vec(unescape(fields[4]))),
        fields[split + 1].to_string(),
        fields[2].to_string(),
        fields[split + 2].to_string(),
    ))
}

pub(crate) fn unescape(field: &str) -> Vec<u8> {
    let bytes = field.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match octal_byte(bytes, i) {
            Some(byte) => {
                out.push(byte);
                i += 4;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    out
}

// Sample: `\040` is a space. Summed wide and refused above 255, because `\400` overflows a u8 mid-sum.
fn octal_byte(bytes: &[u8], i: usize) -> Option<u8> {
    if bytes[i] != b'\\' || i + 3 >= bytes.len() {
        return None;
    }
    let digits = &bytes[i + 1..=i + 3];
    if !digits.iter().all(|b| (b'0'..=b'7').contains(b)) {
        return None;
    }
    u8::try_from(
        digits
            .iter()
            .fold(0u32, |value, b| value * 8 + u32::from(b - b'0')),
    )
    .ok()
}
