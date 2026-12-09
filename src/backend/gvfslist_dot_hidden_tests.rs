use super::*;
use crate::backend::testdir::TestDir;
use std::os::unix::fs::PermissionsExt;
use std::time::{SystemTime, UNIX_EPOCH};

const RULE_ROW: &str = "smb://h/share/%2Ehidden\t16\t(regular)\ttime::modified=1";
const CHILD_ROWS: &str = concat!(
    "smb://h/share/desktop.ini\t1\t(regular)\ttime::modified=1\n",
    "smb://h/share/keep.ini\t2\t(regular)\ttime::modified=1\n",
    "smb://h/share/sub\t3\t(directory)\ttime::modified=1\n",
);

fn names(listing: &Listing) -> Vec<&str> {
    (0..listing.len())
        .map(|index| listing.name(index))
        .collect()
}

#[test]
fn gio_dot_hidden_filters_exact_names_and_preserves_cached_rows() {
    let d = TestDir::new("gio-dot-hidden");
    std::fs::write(
        d.join(".hidden"),
        b"desktop.ini\r\n*.ini\nsub/keep.ini\nraw-\xff\n",
    )
    .unwrap();
    let fake = fake_gio(
        &d,
        "gio",
        &format!(
            "#!/bin/sh\ncat <<'ROWS'\n{RULE_ROW}\n{CHILD_ROWS}smb://h/share/raw-%FF\t4\t(regular)\ttime::modified=1\nsmb://h/share/raw-%EF%BF%BD\t5\t(regular)\ttime::modified=1\nROWS\n"
        ),
    );
    let path = d.path().to_str().unwrap();
    let timeout = Duration::from_secs(5);
    let (visible, _) = list_via_gio(path, false, &fake, timeout).unwrap();
    assert_eq!(names(&visible), ["keep.ini", "sub", "raw-\u{fffd}"]);
    assert_eq!(visible.gio_for(2).unwrap().size, 5);

    let (all, _) = list_via_gio(path, true, &fake, timeout).unwrap();
    assert_eq!(
        names(&all),
        [
            ".hidden",
            "desktop.ini",
            "keep.ini",
            "sub",
            "raw-\u{fffd}",
            "raw-\u{fffd}"
        ]
    );
    let hidden: Vec<_> = all.spans.iter().map(|span| span.rule_hidden()).collect();
    assert_eq!(hidden, [false, true, false, false, true, false]);
}

#[test]
fn prefetched_gio_dot_hidden_filters_exact_names() {
    let d = TestDir::new("gio-prefetch-dot-hidden");
    d.file(".hidden", "desktop.ini\n");
    let runtime = d.dir("runtime");
    std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700)).unwrap();
    let start = SystemTime::now() - Duration::from_secs(1);
    let dest = d.file("runtime/gvfs-1.list", &format!("{RULE_ROW}\n{CHILD_ROWS}"));
    let (listing, _) = crate::gvfsprefetch::adopt_in(
        d.path().to_str().unwrap(),
        false,
        &dest,
        start + GIO_TIMEOUT,
        start.duration_since(UNIX_EPOCH).unwrap().as_millis() as u64,
        Some(&runtime),
    )
    .unwrap();
    assert_eq!(names(&listing), ["keep.ini", "sub"]);
}

#[test]
fn gio_dot_hidden_requires_a_regular_row() {
    let d = TestDir::new("gio-no-dot-hidden");
    d.file(".hidden", "desktop.ini\n");
    for rule_row in [
        "",
        "smb://h/share/.hidden\t16\t(symlink)\ttime::modified=1\n",
    ] {
        let fake = fake_gio(
            &d,
            "gio",
            &format!("#!/bin/sh\ncat <<'ROWS'\n{rule_row}{CHILD_ROWS}ROWS\n"),
        );
        crate::backend::iomount::test_reset();
        let (listing, _) = list_via_gio(
            d.path().to_str().unwrap(),
            false,
            &fake,
            Duration::from_secs(5),
        )
        .unwrap();
        assert_eq!(names(&listing), ["desktop.ini", "keep.ini", "sub"]);
        assert_eq!(crate::backend::iomount::test_calls(), 0);
    }
}

#[test]
fn gio_dot_hidden_skips_the_read_after_the_deadline() {
    let d = TestDir::new("gio-dot-hidden-expired");
    d.file(".hidden", "desktop.ini\n");
    crate::backend::iomount::test_reset();
    let listing = build_listing_before(
        &format!("{RULE_ROW}\n{CHILD_ROWS}"),
        false,
        d.path().to_str().unwrap(),
        Instant::now(),
    )
    .unwrap();
    assert_eq!(names(&listing), ["desktop.ini", "keep.ini", "sub"]);
    assert_eq!(crate::backend::iomount::test_calls(), 0);
}
