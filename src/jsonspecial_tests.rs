use super::*;

#[test]
fn all_special_bytes_and_clean_runs_agree_at_vector_boundaries() {
    for len in 0..=97 {
        let mut bytes = vec![0xc3; len + 1];
        let input = &mut bytes[1..];
        check(input, None);
        for at in 0..len.min(66) {
            for byte in (0..32).chain(*b"\"\\") {
                input[at] = byte;
                check(input, Some(at));
            }
            input[at] = 0xc3;
        }
    }
}

fn check(input: &[u8], expected: Option<usize>) {
    assert_eq!(scalar(input), expected);
    assert_eq!(find_json_string_special(input), expected);
    assert_eq!(find_string_run(input), expected.unwrap_or(input.len()));
    #[cfg(target_arch = "x86_64")]
    // SAFETY: SSE2 is baseline and AVX2 is checked.
    unsafe {
        assert_eq!(sse2(input), expected);
        if std::arch::is_x86_feature_detected!("avx2") {
            assert_eq!(avx2(input), expected);
        }
    }
    #[cfg(target_arch = "aarch64")]
    // SAFETY: NEON is baseline for the AArch64 Linux test target.
    unsafe {
        assert_eq!(neon(input), expected);
    }
}

#[test]
fn decoding_preserves_utf8_errors_and_escape_rules_past_a_vector() {
    let prefix = "a".repeat(65);
    let raw = [b"\"".as_slice(), prefix.as_bytes(), b"\xff\""].concat();
    assert_eq!(
        crate::jsonstring::parse_string(&raw, &mut 0).unwrap_err(),
        "a byte that is not UTF-8 at 66"
    );
    for (escape, expected) in [(r"\ud83d\udcc1", '\u{1f4c1}'), (r"\ud83d", '\u{fffd}')] {
        let raw = format!("\"{prefix}{escape}\"");
        let value = crate::jsonstring::parse_string(raw.as_bytes(), &mut 0).unwrap();
        assert_eq!(value, format!("{prefix}{expected}"));
        let quoted = format!("\"{}\"", crate::json::escape(&value));
        assert_eq!(crate::jsonstring::parse_string(quoted.as_bytes(), &mut 0).unwrap(), value);
    }
    let invalid = format!("\"{prefix}\\q\"");
    assert_eq!(
        crate::jsonstring::parse_string(invalid.as_bytes(), &mut 0).unwrap_err(),
        "an unknown escape at byte 67"
    );
}
