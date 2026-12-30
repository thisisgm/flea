use super::{nibble, HEX};

#[kani::proof]
fn exact_name_hex_preserves_every_byte() {
    let byte: u8 = kani::any();
    assert_eq!(nibble(HEX[usize::from(byte >> 4)]), Some(byte >> 4));
    assert_eq!(nibble(HEX[usize::from(byte & 15)]), Some(byte & 15));
    if let Some(value) = nibble(byte) {
        assert_eq!(HEX[usize::from(value)], byte);
    }
}
