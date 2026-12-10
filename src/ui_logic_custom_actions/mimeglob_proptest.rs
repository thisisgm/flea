use super::{matches, mimeglob::count_steps};
use proptest::prelude::*;

fn reference(pattern: &[u8], value: &[u8]) -> bool {
    let mut prev = vec![false; value.len() + 1];
    prev[0] = true;
    for &p in pattern {
        let mut row = vec![p == b'*' && prev[0]; prev.len()];
        for (index, &v) in value.iter().enumerate() {
            row[index + 1] = match p {
                b'*' => row[index] || prev[index + 1],
                b'?' => prev[index],
                _ => p == v && prev[index],
            };
        }
        prev = row;
    }
    prev[value.len()]
}

proptest! {
    #![proptest_config(crate::proptest_support::proptest_config())]

    #[test]
    fn mime_wildcards_agree_with_reference(
        pattern in "[ab*/?]{0,36}",
        value in "[abc*/?]{0,48}",
    ) {
        let middle = format!("*{pattern}*");
        for glob in [&pattern, &middle] {
            let expected = reference(glob.as_bytes(), value.as_bytes());
            prop_assert_eq!(matches(glob, &value), expected, "pattern={:?} value={:?}", glob, value);
        }
    }

    #[test]
    fn literal_segments_between_stars_do_linear_work(
        repeats in 16usize..=160,
        extra in 0usize..=64,
    ) {
        let alternating = "a*".repeat(repeats);
        let literal = "a".repeat(repeats);
        let pattern = format!("image/{alternating}{literal}b*");
        let value = format!("image/{}", "a".repeat(3 * repeats + extra));
        for (end, expected) in [('c', false), ('b', true)] {
            let value = format!("{value}{end}");
            let (matched, steps) = count_steps(|| matches(&pattern, &value));
            prop_assert_eq!(matched, expected);
            let bound = 4 * (pattern.len() + value.len());
            prop_assert!(steps <= bound, "{steps} matching steps exceed {bound}");
        }
    }
}

#[test]
fn mime_review_cases_stay_within_the_linear_step_bound() {
    let two_star = |n| format!("image/*{}b*", "a".repeat(n));
    let alternating = |n, tail| format!("image/{}{}b{tail}", "a*".repeat(n), "a".repeat(n));
    let value = |n, tail| format!("image/{}{tail}", "a".repeat(n));
    let repeated = format!("{}{}b*", two_star(160), "a".repeat(160));
    let repeated_value = format!("{}{}b", value(320, "b"), "a".repeat(320));
    for (name, pattern, value, expected) in [
        ("middle-160-miss", two_star(160), value(320, "c"), false),
        ("middle-160-hit", two_star(160), value(320, "b"), true),
        ("middle-4000-miss", two_star(4000), value(8000, "c"), false),
        (
            "middle-4000-no-tail",
            two_star(4000),
            value(8000, ""),
            false,
        ),
        (
            "alternating-middle-miss",
            alternating(160, "*"),
            value(480, "c"),
            false,
        ),
        (
            "alternating-middle-hit",
            alternating(160, "*"),
            value(480, "b"),
            true,
        ),
        (
            "alternating-suffix-16-miss",
            alternating(16, ""),
            value(48, "c"),
            false,
        ),
        (
            "alternating-suffix-16-hit",
            alternating(16, ""),
            value(48, "b"),
            true,
        ),
        (
            "alternating-suffix-160-miss",
            alternating(160, ""),
            value(480, "c"),
            false,
        ),
        (
            "alternating-suffix-160-hit",
            alternating(160, ""),
            value(480, "b"),
            true,
        ),
        ("two-long-segments-hit", repeated, repeated_value, true),
        ("short-mime-miss", two_star(127), value(249, ""), false),
        ("4-kib-mime-miss", two_star(2048), value(4090, ""), false),
        (
            "single-star-suffix-miss",
            "image/*aaaab".into(),
            value(320, ""),
            false,
        ),
    ] {
        assert_work(name, &pattern, &value, expected);
    }
}

#[test]
fn mime_question_segments_cross_word_boundaries() {
    let middle = "a?".repeat(70);
    let pattern = format!("image/*{middle}b*??*end");
    for (end, expected) in [('c', false), ('b', true)] {
        let value = format!("image/{}{end}zzend", "a".repeat(280));
        assert_eq!(reference(pattern.as_bytes(), value.as_bytes()), expected);
        assert_work("questions-across-three-words", &pattern, &value, expected);
    }
    let value = String::from_utf8(vec![0xc3, 0xa9]).expect("UTF-8");
    assert!(matches("*??*", &value));
    assert!(!matches("*???*", &value));
}

fn assert_work(name: &str, pattern: &str, value: &str, expected: bool) {
    let (matched, steps) = count_steps(|| matches(pattern, value));
    let bound = 4 * (pattern.len() + value.len());
    println!(
        "{} {name} pattern={} value={} matched={matched} steps={steps} bound={bound}",
        module_path!(),
        pattern.len(),
        value.len(),
    );
    assert_eq!(matched, expected, "{name}");
    assert!(
        steps <= bound,
        "{name}: {steps} matching steps exceed {bound}"
    );
}
