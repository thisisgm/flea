use super::closing_quote;

// Model only the dependency's byte search, keeping Flea's quote scanner live.
pub(super) fn memchr2(a: u8, b: u8, bytes: &[u8]) -> Option<usize> {
    bytes.iter().position(|&byte| byte == a || byte == b)
}

#[kani::proof]
#[kani::unwind(6)]
fn json_closing_quote_is_the_first_unescaped_quote() {
    let byte: u8 = kani::any();
    let bytes = [b'"', byte, b'"', b'"'];
    let final_quote: bool = kani::any();
    let len = if final_quote { 4 } else { 3 };
    let expected = match byte {
        b'"' => Some(1),
        b'\\' => final_quote.then_some(3),
        _ => Some(2),
    };
    assert_eq!(closing_quote(&bytes[..len], 0), expected);
}
