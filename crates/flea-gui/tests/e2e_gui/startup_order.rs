//! crates/flea-gui/startup-order.txt feeds the release link script build.rs writes, one section pattern a line.
use std::collections::HashSet;

// Sample crate roots: whole "Cs9k3SxhrAWiO_3std", and "CseYs*_5taffy" cut short by an impl-number wildcard.
fn names_a_crate_hash(name: &str) -> bool {
    let bytes = name.as_bytes();
    (0..bytes.len().saturating_sub(2)).any(|at| {
        let run = bytes[at + 2..]
            .iter()
            .take_while(|b| b.is_ascii_alphanumeric())
            .count();
        let end = at + 2 + run;
        let whole = run >= 9 && bytes.get(end) == Some(&b'_');
        let cut_at_impl =
            run >= 2 && matches!(bytes[end - 2], b'M' | b'X' | b'Y') && bytes[end - 1] == b's';
        let partial = cut_at_impl && bytes[end..].starts_with(b"*_");
        let digit = if partial { end + 2 } else { end + 1 };
        bytes[at..].starts_with(b"Cs")
            && (whole || partial)
            && bytes.get(digit).is_some_and(u8::is_ascii_digit)
    })
}

fn assert_list_patterns(path: &str, min_names: usize) {
    let text = std::fs::read_to_string(path).unwrap();
    let names: Vec<&str> = text
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    // Far fewer would be a trace that missed the launch, and the layout would cover little of it.
    assert!(names.len() >= min_names, "{path}: {} names", names.len());
    let mut seen = HashSet::new();
    for name in names {
        // A space, parenthesis or bracket would end or change the pattern in the linker script.
        assert!(
            name.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.*".contains(&b)),
            "{path}: {name}"
        );
        assert!(
            !names_a_crate_hash(name),
            "{path}: {name} keeps a crate hash, so the next toolchain would miss it"
        );
        assert!(seen.insert(name), "{path}: {name} is listed twice");
    }
}

#[test]
fn startup_order_lines_are_hash_free_section_patterns() {
    assert_list_patterns(
        concat!(env!("CARGO_MANIFEST_DIR"), "/startup-order.txt"),
        1000,
    );
    assert_list_patterns(
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../src/startup-order.txt"),
        200,
    );
}

// A list recorded with another compiler places less of the launch: impl numbers and inlined helpers move.
#[test]
fn startup_order_was_recorded_with_the_pinned_compiler() {
    let toolchain = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../rust-toolchain.toml"
    ))
    .unwrap();
    let channel = toolchain
        .lines()
        .find_map(|line| line.trim().strip_prefix("channel"))
        .and_then(|rest| rest.trim().strip_prefix('='))
        .map(|value| value.trim().trim_matches('"'));
    assert!(channel.is_some(), "rust-toolchain.toml names no channel");
    for path in [
        concat!(env!("CARGO_MANIFEST_DIR"), "/startup-order.txt"),
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../src/startup-order.txt"),
    ] {
        let list = std::fs::read_to_string(path).unwrap();
        let recorded = list
            .lines()
            .take_while(|line| line.starts_with('#'))
            .find_map(|line| line.strip_prefix("# rustc "));
        assert_eq!(
            recorded,
            channel,
            "{path}: record the list again with tools/flea-startup-order and an unstripped release build of this tree"
        );
    }
}

#[test]
fn a_crate_hash_is_told_from_a_name_that_merely_starts_with_cs() {
    assert!(names_a_crate_hash("_RNvCs9k3SxhrAWiO_3std4main"));
    assert!(!names_a_crate_hash("_RNvCs*_3std4main"));
    assert!(!names_a_crate_hash("_RNvNtCs*_4flea9CsvReader_4read"));
    assert!(names_a_crate_hash("_RNvNtNtCseYs*_5taffy4tree"));
    assert!(!names_a_crate_hash(
        "_RNvXs*_NtB*_9CsvReaderNtNtCs*_4core3fmt"
    ));
}

#[test]
fn startup_order_recorder_cleans_only_its_own_trace_directory() {
    let output = std::process::Command::new("bash")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/startup-order-tool.sh"
        ))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
