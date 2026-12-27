use super::*;

const NOTICE: &[&str] = &["changed", "watchoverflow"];

#[test]
fn failed_relist_releases_the_watch_invalidation() {
    // Root can still list a directory whose permission bits are zero.
    // SAFETY: geteuid takes no arguments and has no memory preconditions.
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new();
    let scope = f.scope();
    let mut wire = Wire::new(&f);
    wire.list(&scope, false);
    fs::set_permissions(&scope, fs::Permissions::from_mode(0o000)).unwrap();
    let dirty = kinds(&wire.settled());
    wire.send(&format!(
        r#"{{"c":"list","path":"{}","hidden":false,"first":16}}"#,
        path_text(&scope)
    ));
    let failed = kinds(&wire.settled());
    fs::set_permissions(&scope, fs::Permissions::from_mode(0o755)).unwrap();
    let restored = kinds(&wire.settled());
    wire.list(&scope, false);
    fs::write(scope.join("new.txt"), b"new").unwrap();
    let recovered = kinds(&wire.settled());
    assert_eq!(dirty, ["changed"]);
    assert_eq!(failed, ["error"]);
    assert_eq!(restored, ["changed"]);
    assert_eq!(recovered, ["changed"]);
}

#[test]
fn git_metadata_rules_invalidate_a_listing_with_hidden_off() {
    let f = Fixture::new();
    let scope = f.scope();
    let mut wire = Wire::new(&f);
    for name in [".gitignore", ".git", ".gitattributes"] {
        wire.list(&scope, false);
        fs::write(scope.join(name), b"hit.txt\n").unwrap();
        assert_eq!(kinds(&wire.settled()), ["changed"], "{name}");
    }
}

fn mixed_peek_overflow(hidden: bool) {
    let f = Fixture::new();
    let scope = f.scope();
    let visible = scope.join("visible");
    let uncovered = scope.join("uncovered");
    fs::create_dir(&visible).unwrap();
    fs::create_dir(&uncovered).unwrap();
    let mut wire = Wire::new(&f);
    wire.list(&scope, hidden);
    wire.peek(&visible, hidden);
    wire.peek(&uncovered, hidden);
    fs::rename(&uncovered, scope.join("old")).unwrap();
    fs::create_dir(&uncovered).unwrap();
    wire.peek(&uncovered, hidden);
    wire.settled();
    let max: usize = fs::read_to_string("/proc/sys/fs/inotify/max_queued_events")
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    wire.pause(|| churn(&visible, false, max / 2 + 1));
    let batch = wire.settled();
    let notices: Vec<_> = batch
        .iter()
        .filter_map(|line| {
            let ty = kind(line);
            NOTICE.contains(&ty.as_str()).then(|| (ty, field_str(line, "path").unwrap()))
        })
        .collect();
    assert_eq!(
        notices,
        [
            ("changed".into(), visible.to_str().unwrap().into()),
            (
                if hidden { "changed" } else { "watchoverflow" }.into(),
                uncovered.to_str().unwrap().into()
            ),
        ],
        "{batch:?}"
    );
}

#[test]
fn mixed_peek_overflow_delivers_once_with_hidden_off() {
    mixed_peek_overflow(false);
}

#[test]
fn mixed_peek_overflow_delivers_once_with_hidden_on() {
    mixed_peek_overflow(true);
}
