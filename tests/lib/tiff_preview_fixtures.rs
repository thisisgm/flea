// Minimal first directories exercise the limits without storing large images.
pub fn oversized() -> [Vec<u8>; 3] {
    let too_many_pixels = directory(false, (11_000, 10_000), 1, 8, 1);
    let too_many_bytes = directory(true, (8_000, 8_000), 3, 32, 1);
    let mut too_many_entries = b"II+\0\x08\0\0\0".to_vec();
    too_many_entries.extend_from_slice(&16u64.to_le_bytes());
    too_many_entries.extend_from_slice(&65_536u64.to_le_bytes());
    too_many_entries.resize(24 + 65_536 * 20 + 8, 0);
    [too_many_pixels, too_many_bytes, too_many_entries]
}

pub fn small(big: bool, orientation: u16) -> Vec<u8> {
    directory(big, (2, 1), 1, 8, orientation)
}

pub fn directory(
    big: bool,
    (width, height): (u32, u32),
    samples: u16,
    bits: u16,
    orientation: u16,
) -> Vec<u8> {
    let offset: u32 = if big {
        16 + 8 + 11 * 20 + 8
    } else {
        8 + 2 + 11 * 12 + 4
    };
    let short = |value: u16| u32::from(value);
    let entries = [
        (256u16, 4u16, 1u32, width),
        (257, 4, 1, height),
        (258, 3, 1, short(bits)),
        (259, 3, 1, 1),                                // Uncompressed
        (262, 3, 1, if samples == 1 { 1 } else { 2 }), // Gray or RGB
        (273, 4, 1, offset),
        (274, 3, 1, short(orientation)),
        (277, 3, 1, short(samples)),
        (278, 4, 1, height),
        (279, 4, 1, 2),
        (339, 3, 1, if bits == 32 { 3 } else { 1 }), // Float or unsigned
    ];
    let mut bytes = if big {
        let mut header = b"II+\0\x08\0\0\0".to_vec();
        header.extend_from_slice(&16u64.to_le_bytes());
        header.extend_from_slice(&(entries.len() as u64).to_le_bytes());
        header
    } else {
        let mut header = b"II*\0".to_vec();
        header.extend_from_slice(&8u32.to_le_bytes());
        header.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        header
    };
    for (tag, kind, count, value) in entries {
        bytes.extend_from_slice(&tag.to_le_bytes());
        bytes.extend_from_slice(&kind.to_le_bytes());
        if big {
            bytes.extend_from_slice(&u64::from(count).to_le_bytes());
            bytes.extend_from_slice(&u64::from(value).to_le_bytes());
        } else {
            bytes.extend_from_slice(&count.to_le_bytes());
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    bytes.extend_from_slice(if big { &[0; 8][..] } else { &[0; 4] });
    bytes.extend_from_slice(&[0, 255]);
    bytes
}
