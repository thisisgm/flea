use super::unescape;

#[kani::proof]
#[kani::unwind(6)]
fn trash_hex_escape_rejects_plus_followed_by_any_hex_digit() {
    let digit = kani::any_where(u8::is_ascii_hexdigit);
    let mut bytes = *br"/a\x+0";
    bytes[5] = digit;
    // SAFETY: The only symbolic byte is an ASCII hex digit.
    let text = unsafe { std::str::from_utf8_unchecked(&bytes) };
    assert!(unescape(text).is_none());
}
