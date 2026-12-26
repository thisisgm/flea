use super::*;

#[test]
fn long_line_reply_is_bounded_and_other_rows_arrive() {
    if crate::backend::sandboxprobe::skipped() {
        return;
    }
    let mut f = Fixture::new();
    let needle_at = 1024 * 1024;
    let mut line = vec![b'x'; needle_at];
    line.extend_from_slice(b"needle-long");
    line.extend_from_slice(&vec![b'y'; 3 * 1024 * 1024]);
    line.push(b'\n');
    std::fs::write(f.root.join("huge.js"), &line).unwrap();
    std::fs::write(f.root.join("other.txt"), "needle-long other\n").unwrap();
    f.search(false, 1, 10);
    f.finish();
    assert_eq!(f.st.listing.len(), 2);
    let wire = f.text();
    assert!(wire.len() < 64 * 1024, "reply grew to {} bytes", wire.len());
    let held = f.st.contents.held.as_ref().unwrap();
    let huge = held
        .matches
        .iter()
        .find(|hit| hit.path == "huge.js")
        .unwrap();
    assert_eq!(huge.line_no, 1);
    assert!(
        huge.line.len() <= 4096,
        "snippet length {}",
        huge.line.len()
    );
    assert!(
        huge.line.contains("needle-long"),
        "snippet lost the match near byte {needle_at}"
    );
    let other = held
        .matches
        .iter()
        .find(|hit| hit.path == "other.txt")
        .unwrap();
    assert_eq!(other.line, "needle-long other");
}

#[test]
fn long_line_cut_stays_on_a_character_boundary() {
    if crate::backend::sandboxprobe::skipped() {
        return;
    }
    let mut f = Fixture::new();
    let mut line = b"a".to_vec();
    line.extend_from_slice("é".repeat(100_000).as_bytes());
    line.push(b'b');
    line.extend_from_slice("needle-wide".as_bytes());
    line.extend_from_slice("é".repeat(100_000).as_bytes());
    line.push(b'\n');
    std::fs::write(f.root.join("wide.js"), &line).unwrap();
    f.request(&format!(
        r#"{{"c":"searchcontents","path":"{}","query":"needle-wide","gen":1,"count":10}}"#,
        escape(&f.root.to_string_lossy())
    ));
    f.finish();
    let held = f.st.contents.held.as_ref().unwrap();
    let hit = &held.matches[0];
    assert_eq!(hit.line_no, 1);
    assert!(hit.line.len() <= 4096, "snippet bytes {}", hit.line.len());
    assert!(hit.line.contains("needle-wide"));
    assert!(!hit.line.contains('\u{fffd}'), "cut split a character");
}

fn search(f: &mut Fixture, query: &str) -> String {
    f.request(&format!(
        r#"{{"c":"searchcontents","path":"{}","query":"{query}","gen":1,"count":10}}"#,
        escape(&f.root.to_string_lossy())
    ));
    f.finish();
    f.st.contents.held.as_ref().unwrap().matches[0].line.clone()
}

#[test]
fn a_long_line_matching_everywhere_is_still_one_row() {
    if crate::backend::sandboxprobe::skipped() {
        return;
    }
    let mut f = Fixture::new();
    // 1.5 million matches: rg describes them in over 64 MiB of JSON, which used to fail the search.
    std::fs::write(f.root.join("dense.js"), "ab".repeat(1_500_000) + "\n").unwrap();
    let line = search(&mut f, "a");
    assert_eq!(line, "ab".repeat(2048));
}

#[test]
fn non_utf8_long_line_stays_within_4096_bytes() {
    if crate::backend::sandboxprobe::skipped() {
        return;
    }
    let mut f = Fixture::new();
    let mut line = b"needle".to_vec();
    line.extend(std::iter::repeat_n(0xff, 5000));
    line.push(b'\n');
    std::fs::write(f.root.join("lossy.bin"), &line).unwrap();
    let got = search(&mut f, "needle");
    assert!(got.len() <= 4096, "lossy row grew to {} bytes", got.len());
    assert!(got.starts_with("needle"));
}
