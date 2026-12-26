// Bounded RFC 1951 inflate and the ZIP/gzip checksum shared by model and image thumbnailers.
mod huffman;

use huffman::{dynamic_trees, fixed_trees, Bits, Huffman};

type Result<T> = std::result::Result<T, String>;
pub const MAX_EXPANDED: usize = 256 * 1024 * 1024;
const BLOCK_SLACK: usize = 256;
const BYTES_PER_BLOCK: usize = 128;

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

fn max_blocks(expected: usize) -> usize {
    expected / BYTES_PER_BLOCK + BLOCK_SLACK
}

fn decode_huffman(
    bits: &mut Bits<'_>,
    literal: &Huffman,
    distance: &Huffman,
    expected: usize,
    out: &mut Vec<u8>,
) -> Result<()> {
    loop {
        let symbol = literal.decode(bits)?;
        match symbol {
            0..=255 => {
                if out.len() >= expected {
                    return Err("deflate output exceeds declared size".into());
                }
                out.push(symbol as u8);
            }
            256 => return Ok(()),
            257..=285 => {
                let n = LENGTHS[symbol - 257] + bits.get(EXTRA[symbol - 257])?;
                let d = distance.decode(bits)?;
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
    let block_limit = max_blocks(expected);
    let mut blocks = 0usize;
    loop {
        blocks += 1;
        if blocks > block_limit {
            return Err("deflate stream exceeds block limit".into());
        }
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
            1 => {
                let (literal, distance) = fixed_trees();
                decode_huffman(&mut bits, literal, distance, expected, &mut out)?;
            }
            2 => {
                let (literal, distance) = dynamic_trees(&mut bits)?;
                decode_huffman(&mut bits, &literal, &distance, expected, &mut out)?;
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

    struct BitWriter {
        bytes: Vec<u8>,
        bit: usize,
    }

    impl BitWriter {
        fn new() -> Self {
            Self { bytes: Vec::new(), bit: 0 }
        }
        fn push_lsb(&mut self, value: u32, count: usize) {
            for i in 0..count {
                if self.bit.is_multiple_of(8) {
                    self.bytes.push(0);
                }
                if ((value >> i) & 1) != 0 {
                    self.bytes[self.bit / 8] |= 1 << (self.bit % 8);
                }
                self.bit += 1;
            }
        }
        fn push_msb(&mut self, value: u32, count: usize) {
            for i in (0..count).rev() {
                self.push_lsb((value >> i) & 1, 1);
            }
        }
        fn push_final_stored(&mut self, payload: &[u8]) {
            self.push_lsb(1, 1);
            self.push_lsb(0, 2);
            let pad = (8 - (self.bit % 8)) % 8;
            self.push_lsb(0, pad);
            let len = u16::try_from(payload.len()).unwrap();
            self.bytes.extend_from_slice(&len.to_le_bytes());
            self.bytes.extend_from_slice(&(!len).to_le_bytes());
            self.bytes.extend_from_slice(payload);
            self.bit = self.bytes.len() * 8;
        }
    }

    fn empty_fixed_blocks(count: usize, payload: &[u8]) -> Vec<u8> {
        let mut w = BitWriter::new();
        for _ in 0..count {
            // Non-final fixed Huffman block (010) followed by 7-bit EOB (0000000).
            w.push_lsb(0b010, 3);
            w.push_msb(0, 7);
        }
        w.push_final_stored(payload);
        w.bytes
    }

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

    #[test]
    fn empty_deflate_blocks_are_rejected_by_block_budget() {
        let ok = empty_fixed_blocks(BLOCK_SLACK - 1, b"ok");
        assert_eq!(inflate(&ok, 2, false).unwrap(), b"ok");

        let over = empty_fixed_blocks(BLOCK_SLACK, b"ok");
        assert!(inflate(&over, 2, false).unwrap_err().contains("block limit"));

        let flood = empty_fixed_blocks(10_000, b"ok");
        assert!(inflate(&flood, 2, false).unwrap_err().contains("block limit"));

        let mut stored_empty = Vec::new();
        for _ in 0..BLOCK_SLACK {
            stored_empty.extend_from_slice(&[0x00, 0x00, 0x00, 0xFF, 0xFF]);
        }
        stored_empty.extend_from_slice(&[0x01, 0x00, 0x00, 0xFF, 0xFF]);
        assert!(inflate(&stored_empty, 0, false).unwrap_err().contains("block limit"));
    }

    #[test]
    fn flushed_stream_with_over_64_empty_blocks_succeeds() {
        let chunk = vec![b'x'; 4096];
        let mut stream = Vec::new();
        let mut expected = Vec::new();
        let len = u16::try_from(chunk.len()).unwrap();
        for _ in 0..80 {
            stream.push(0x00);
            stream.extend_from_slice(&len.to_le_bytes());
            stream.extend_from_slice(&(!len).to_le_bytes());
            stream.extend_from_slice(&chunk);
            expected.extend_from_slice(&chunk);
            // Z_SYNC_FLUSH empty stored block between parallel compressor chunks.
            stream.extend_from_slice(&[0x00, 0x00, 0x00, 0xFF, 0xFF]);
        }
        stream.extend_from_slice(&[0x01, 0x04, 0x00, 0xFB, 0xFF, b'd', b'o', b'n', b'e']);
        expected.extend_from_slice(b"done");
        assert_eq!(inflate(&stream, expected.len(), false).unwrap(), expected);
        assert!(max_blocks(8 * 1024 * 1024) >= 65_792);
    }

    #[test]
    fn tiny_non_empty_blocks_are_rejected_by_total_block_budget() {
        let build = |n: usize| {
            let mut w = BitWriter::new();
            for _ in 0..n - 1 {
                w.push_lsb(0b010, 3);
                // Fixed Huffman code for 'a' (97): 8-bit 48 + 97 = 145, then 7-bit EOB 0.
                w.push_msb(48 + u32::from(b'a'), 8);
                w.push_msb(0, 7);
            }
            w.push_final_stored(b"a");
            w.bytes
        };
        let at_cap = max_blocks(BLOCK_SLACK);
        assert_eq!(inflate(&build(at_cap), at_cap, false).unwrap(), vec![b'a'; at_cap]);
        let over_cap = max_blocks(BLOCK_SLACK + 1) + 1;
        assert!(inflate(&build(over_cap), over_cap, false).unwrap_err().contains("block limit"));
    }
}
