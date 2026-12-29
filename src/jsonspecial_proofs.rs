use super::find_json_string_special;

#[kani::proof]
#[kani::unwind(3)]
fn json_scanner_finds_exactly_the_bytes_that_need_escaping() {
    let byte = kani::any();
    assert_eq!(
        find_json_string_special(&[byte]),
        (byte < 0x20 || byte == b'"' || byte == b'\\').then_some(0),
    );
}
