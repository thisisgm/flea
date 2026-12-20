use super::*;

fn image(width: u32, height: u32, ops: &[u8]) -> Vec<u8> {
    let mut bytes = b"qoif".to_vec();
    bytes.extend(width.to_be_bytes());
    bytes.extend(height.to_be_bytes());
    bytes.extend([4, 0]);
    bytes.extend(ops);
    bytes.extend(END);
    bytes
}

#[test]
fn all_qoi_opcodes_preserve_rgb_and_alpha() {
    let ops = [
        0xfe, 9, 8, 7, // RGB
        0xff, 1, 2, 3, 4,    // RGBA, hashes to 14
        0x7f, // DIFF +1 on each channel
        0xa1, 0x97, // LUMA, green +1, red +2, blue unchanged
        14,   // INDEX
        0xc1, // RUN, two pixels
    ];
    let decoded = decode(&image(7, 1, &ops), u64::MAX).unwrap();
    assert_eq!(
        decoded.pixels.as_chunks::<4>().0,
        &[
            [9, 8, 7, 255],
            [1, 2, 3, 4],
            [2, 3, 4, 4],
            [4, 4, 4, 4],
            [1, 2, 3, 4],
            [1, 2, 3, 4],
            [1, 2, 3, 4],
        ]
    );
}

#[test]
fn malformed_and_oversized_qoi_inputs_decline() {
    for bytes in [
        image(1, 1, &[0xff, 1, 2, 3]),
        image(1, 1, &[0xc1]),
        image(1, 1, &[0xc0, 0xc0]),
        image(1, 1, &[0x80]),
        image(u32::MAX, 1, &[0xc0]),
        image(0, 1, &[0xc0]),
        image(32_768, 32_768, &[0xc0]),
        vec![0; MAX_INPUT + 1],
    ] {
        assert!(matches!(
            decode(&bytes, u64::MAX),
            Err(DecodeError::Refused)
        ));
    }
    let mut bytes = image(1, 1, &[0xc0]);
    bytes.pop();
    assert!(matches!(
        decode(&bytes, u64::MAX),
        Err(DecodeError::Refused)
    ));
}
