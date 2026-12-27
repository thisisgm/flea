fn check(case: &str) {
    let result = std::process::Command::new("python3")
        .args([
            "-B",
            "-c",
            include_str!("search-watch-noop.py"),
            env!("CARGO_BIN_EXE_flea"),
            case,
        ])
        .output()
        .expect("search watch protocol test needs python3");
    assert!(
        result.status.success(),
        "{case}: {}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn unrelated_bursts_keep_the_search_listing() {
    check("burst");
}

#[test]
fn a_symlink_row_follows_its_directory_target() {
    check("symlink");
}

#[test]
fn a_hard_link_row_refreshes_on_a_sibling_write() {
    check("hardlink");
    check("scrolled-hardlink");
}

#[test]
fn tagged_text_suppresses_unrelated_additions() {
    check("tags");
}

#[test]
fn unreadable_scope_stays_quiet_on_unrelated_creates() {
    check("unreadable");
}

#[test]
fn overflowed_scope_stays_quiet_on_later_unrelated_creates() {
    check("overflow");
}

#[test]
fn untagged_candidates_stay_quiet() {
    check("excluded-tag");
}

#[test]
fn hidden_typo_candidates_stay_quiet() {
    check("excluded-typo");
}

#[test]
fn tagged_moves_publish_only_complete_transitions() {
    check("tagged-atomic");
}
