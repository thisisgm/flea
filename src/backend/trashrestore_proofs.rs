use super::{matches_time, stamp_secs};

#[kani::proof]
#[kani::unwind(8)]
fn trash_stamp_rejects_plus_followed_by_any_digit() {
    let mut stamp = *b"2026-01-01T00:00:+0";
    stamp[18] = kani::any_where(u8::is_ascii_digit);
    // SAFETY: The only symbolic byte is an ASCII digit.
    let text = unsafe { std::str::from_utf8_unchecked(&stamp) };
    assert!(stamp_secs(text).is_none());
}

const VALID: &str = "2026-01-01T00:00:05";

fn malformed_seconds() -> [u8; 19] {
    let mut stamp = *b"2026-01-01T00:00:05";
    stamp[17] = kani::any_where(|byte: &u8| byte.is_ascii() && !byte.is_ascii_digit());
    stamp
}

#[kani::proof]
#[kani::unwind(8)]
fn trash_match_refuses_malformed_journal_seconds() {
    let stamp = malformed_seconds();
    // SAFETY: The only symbolic byte is ASCII.
    let text = unsafe { std::str::from_utf8_unchecked(&stamp) };
    assert!(!matches_time(text, Some(VALID)));
}

#[kani::proof]
#[kani::unwind(8)]
fn trash_match_refuses_malformed_provider_seconds() {
    let stamp = malformed_seconds();
    // SAFETY: The only symbolic byte is ASCII.
    let text = unsafe { std::str::from_utf8_unchecked(&stamp) };
    assert!(!matches_time(VALID, Some(text)));
}

// One text stands for every stamp the parser refuses; any other text reads as an arbitrary time.
fn parsed(stamp: &str) -> Option<i64> {
    (stamp != "malformed").then(|| i64::from(kani::any::<i32>()))
}

#[kani::proof]
#[kani::unwind(20)]
#[kani::stub(super::stamp_secs, parsed)]
fn trash_match_refuses_every_unparsed_stamp() {
    assert!(!matches_time("malformed", Some("stamp")));
    assert!(!matches_time("stamp", Some("malformed")));
    assert!(!matches_time("malformed", Some("malformed")));
    assert!(!matches_time("malformed", None));
    assert!(!matches_time("malformed", Some("")));
    assert!(matches_time("stamp", None));
    assert!(matches_time("stamp", Some("")));
}
