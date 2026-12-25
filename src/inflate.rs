// Bounded RFC 1951 inflate and the ZIP/gzip checksum shared by model and image thumbnailers.
mod huffman;

use huffman::{trees, Bits};

type Result<T> = std::result::Result<T, String>;
pub const MAX_EXPANDED: usize = 256 * 1024 * 1024;

const LENGTHS: [usize; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
    131, 163, 195, 227, 258,
];
const EXTRA: [usize; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DISTANCE: [usize; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];

// One entry per byte value, so a checksum takes one lookup per byte instead of eight shifts.
const CRC32_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc = CRC32_TABLE[((crc ^ u32::from(byte)) & 0xff) as usize] ^ (crc >> 8);
    }
    !crc
}

pub fn inflate(bytes: &[u8], expected: usize, zlib: bool) -> Result<Vec<u8>> {
    if expected > MAX_EXPANDED {
        return Err("expanded stream exceeds its bound".into());
    }
    let source = if zlib {
        if bytes.len() < 6
            || bytes[0] & 15 != 8
            || bytes[0] >> 4 > 7
            || bytes[1] & 32 != 0
            || !u16::from_be_bytes([bytes[0], bytes[1]]).is_multiple_of(31)
        {
            return Err("invalid zlib stream".into());
        }
        &bytes[2..bytes.len() - 4]
    } else {
        bytes
    };
    let mut bits = Bits { bytes: source, bit: 0 };
    let mut out = Vec::new();
    loop {
        let last = bits.get(1)? != 0;
        match bits.get(2)? {
            0 => {
                bits.bit = bits.bit.div_ceil(8) * 8;
                let len = bits.get(16)?;
                if bits.get(16)? != (len ^ 65_535) || len > expected - out.len() {
                    return Err("invalid stored deflate block".into());
                }
                for _ in 0..len {
                    out.push(bits.get(8)? as u8);
                }
            }
            kind @ (1 | 2) => {
                let (literal, distance) = trees(&mut bits, kind == 1)?;
                loop {
                    let symbol = literal.decode(&mut bits)?;
                    match symbol {
                        0..=255 => {
                            if out.len() >= expected {
                                return Err("deflate output exceeds declared size".into());
                            }
                            out.push(symbol as u8);
                        }
                        256 => break,
                        257..=285 => {
                            let n = LENGTHS[symbol - 257] + bits.get(EXTRA[symbol - 257])?;
                            let d = distance.decode(&mut bits)?;
                            if d >= DISTANCE.len() {
                                return Err("invalid deflate distance".into());
                            }
                            let back = DISTANCE[d] + bits.get(if d < 4 { 0 } else { d / 2 - 1 })?;
                            if back > out.len() || n > expected - out.len() {
                                return Err("deflate back-reference exceeds its bound".into());
                            }
                            for _ in 0..n {
                                out.push(out[out.len() - back]);
                            }
                        }
                        _ => return Err("invalid deflate symbol".into()),
                    }
                }
            }
            _ => return Err("reserved deflate block".into()),
        }
        if last {
            break;
        }
    }
    if out.len() != expected || bits.bit.div_ceil(8) != source.len() {
        return Err("deflate size mismatch".into());
    }
    if zlib {
        let (mut a, mut b) = (1u32, 0u32);
        for &v in &out {
            a = (a + u32::from(v)) % 65_521;
            b = (b + a) % 65_521;
        }
        if bytes[bytes.len() - 4..] != ((b << 16) | a).to_be_bytes() {
            return Err("zlib checksum mismatch".into());
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    // The bitwise definition (reflected polynomial 0xedb88320) that the table replaces.
    fn bitwise(bytes: &[u8]) -> u32 {
        let mut crc = !0u32;
        for &byte in bytes {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
            }
        }
        !crc
    }

    #[test]
    fn crc32_matches_the_bitwise_definition() {
        assert_eq!(crc32(b""), 0);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        let bytes: Vec<u8> = (0..70_000u32).map(|i| (i.wrapping_mul(i) >> 7) as u8).collect();
        for length in [1, 2, 255, 256, 65_537, bytes.len()] {
            assert_eq!(crc32(&bytes[..length]), bitwise(&bytes[..length]), "{length}");
        }
        for byte in 0..=u8::MAX {
            assert_eq!(crc32(&[byte]), bitwise(&[byte]), "{byte}");
        }
    }
}
