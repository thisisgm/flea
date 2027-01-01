// Unit tests for exact 32 KiB stderr forwarding and bounded resolver handler display.
use super::mime::{ResolverBudget, handler_name};
use std::borrow::Cow;

const STDERR_CAP: usize = 32 * 1024;

#[test]
fn forward_stderr_exact_32k_without_lf_emits_exact_cap() {
    let mut budget = ResolverBudget::start();
    let mut out = Vec::new();
    let payload = vec![b'A'; STDERR_CAP];
    budget.forward_stderr_to(&payload, &mut out);
    assert_eq!(out.len(), STDERR_CAP);
    assert!(out.ends_with(b"\n"));
    assert!(out[..STDERR_CAP - 1].iter().all(|&b| b == b'A'));

    // Further calls emit zero bytes once budget is exhausted.
    budget.forward_stderr_to(b"trailing diagnostic\n", &mut out);
    assert_eq!(out.len(), STDERR_CAP);

    // Larger non-LF payloads also stay strictly at 32,768 bytes.
    let mut budget2 = ResolverBudget::start();
    let mut out2 = Vec::new();
    budget2.forward_stderr_to(&vec![b'B'; 40 * 1024], &mut out2);
    assert_eq!(out2.len(), STDERR_CAP);
    assert!(out2.ends_with(b"\n"));
}

#[test]
fn forward_stderr_split_unterminated_calls_never_exceed_32k() {
    let mut budget = ResolverBudget::start();
    let mut out = Vec::new();
    budget.forward_stderr_to(&vec![b'A'; 16_383], &mut out);
    assert_eq!(out.len(), 16_384);
    assert!(out.ends_with(b"\n"));

    budget.forward_stderr_to(&vec![b'B'; 16_384], &mut out);
    assert_eq!(out.len(), STDERR_CAP);
    assert!(out.ends_with(b"\n"));
    assert!(out[16_384..STDERR_CAP - 1].iter().all(|&b| b == b'B'));

    budget.forward_stderr_to(b"extra\n", &mut out);
    assert_eq!(out.len(), STDERR_CAP);
}

#[test]
fn forward_stderr_backs_off_utf8_2_3_and_4_byte_boundaries() {
    let samples: [&[u8]; 3] = [
        "\u{00E9}".as_bytes(),
        "\u{20AC}".as_bytes(),
        "\u{10348}".as_bytes(),
    ];
    let cap = STDERR_CAP - 1;
    for seq in samples {
        for offset in 1..seq.len() {
            let mut payload = vec![b'x'; STDERR_CAP + 8];
            let start = cap - offset;
            payload[start..start + seq.len()].copy_from_slice(seq);
            let mut budget = ResolverBudget::start();
            let mut out = Vec::new();
            budget.forward_stderr_to(&payload, &mut out);
            assert!(out.len() <= STDERR_CAP, "len={} offset={offset}", out.len());
            assert!(out.ends_with(b"\n"));
            assert_eq!(out.len(), start + 1);
            let text = std::str::from_utf8(&out).expect("valid UTF-8");
            assert!(text.ends_with('\n'));
        }
    }
}

#[test]
fn handler_name_bounds_long_ids_without_breaking_utf8() {
    assert_eq!(handler_name(""), Cow::Borrowed("nothing"));
    assert_eq!(handler_name("rival.desktop"), Cow::Borrowed("rival.desktop"));

    let exact = "a".repeat(256);
    assert_eq!(handler_name(&exact), Cow::Borrowed(exact.as_str()));

    let over = "a".repeat(257);
    let shown = handler_name(&over);
    assert_eq!(shown.len(), 256);
    assert!(shown.ends_with("..."));
    assert!(matches!(shown, Cow::Owned(_)));

    let huge = format!("{}.desktop", "x".repeat(40_952));
    let shown_huge = handler_name(&huge);
    assert_eq!(shown_huge.len(), 256);
    assert!(shown_huge.ends_with("..."));

    for ch in ['\u{00E9}', '\u{20AC}', '\u{10348}'] {
        let mut s = "a".repeat(252);
        s.push(ch);
        s.push_str(".desktop");
        let bounded = handler_name(&s);
        assert!(bounded.len() <= 256, "len={}", bounded.len());
        assert!(bounded.ends_with("..."));
        assert!(!bounded.contains(ch));
    }
}

#[test]
fn filemanager1_service_text_boundary_matches_1_mib_read_limit() {
    use super::{MARK, MIMEAPPS_MAX, exec_line, service_text};
    let head = "/usr/bin/true ";
    let fit_exec = format!("{head}{}", "x".repeat(1_048_456 - head.len()));
    let fit_pkg = format!("[D-BUS Service]\nName=org.freedesktop.FileManager1\nExec={fit_exec}\n");
    assert_eq!(fit_pkg.len(), 1_048_512);
    let fit_out = service_text(exec_line(&fit_pkg).expect("fit exec"));
    assert_eq!(fit_out.len() as u64, MIMEAPPS_MAX);
    assert!(fit_out.starts_with(MARK));

    let over_exec = format!("{head}{}", "x".repeat(1_048_457 - head.len()));
    let over_pkg = format!("[D-BUS Service]\nName=org.freedesktop.FileManager1\nExec={over_exec}\n");
    assert_eq!(over_pkg.len(), 1_048_513);
    let over_out = service_text(exec_line(&over_pkg).expect("over exec"));
    assert_eq!(over_out.len() as u64, MIMEAPPS_MAX + 1);
}
