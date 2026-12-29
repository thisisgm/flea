use super::stamp_secs;

#[kani::proof]
#[kani::unwind(8)]
fn trash_stamp_rejects_plus_followed_by_any_digit() {
    let mut stamp = *b"2026-01-01T00:00:+0";
    stamp[18] = kani::any_where(u8::is_ascii_digit);
    // SAFETY: The only symbolic byte is an ASCII digit.
    let text = unsafe { std::str::from_utf8_unchecked(&stamp) };
    assert!(stamp_secs(text).is_none());
}
