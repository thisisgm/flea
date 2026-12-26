use super::*;
use crate::backend::testdir::TestDir;
use std::os::unix::fs::PermissionsExt;

// Name order, which every column asks for unless its folder remembers another.
pub(super) fn names(hidden_last: bool) -> Order {
    Order {
        hidden_last,
        by: None,
        folder_size: crate::backend::proto::dircount::DirSizeMode::Size,
    }
}

pub(super) fn tables() -> (Db, Names) {
    (Db::load(), Names::load())
}

#[test]
fn a_peek_answers_names_marks_and_the_directory_bit_with_directories_first() {
    let d = TestDir::new("peek");
    d.dir("sub");
    d.file("a.txt", "body");
    d.file("b.png", "");
    let (mime, icons) = tables();
    let line = peek_line(
        &d.path().to_string_lossy(),
        10,
        false,
        names(false),
        "",
        &mime,
        &icons,
    );
    assert!(line.starts_with(r#"{"t":"peeked""#));
    // The flag the request carried, so an asker can tell its own reply from the other's.
    assert!(
        line.contains(r#""hidden":false"#),
        "the reply says what it was asked for: {}",
        line
    );
    // The marker file the sandbox carries is a dotfile, so hidden false drops it.
    assert!(
        line.contains(r#""n":4"#) || line.contains(r#""n":3"#),
        "got {}",
        line
    );
    let sub = line.find(r#""n":"sub""#).expect("the directory row");
    let txt = line.find(r#""n":"a.txt""#).expect("the file row");
    assert!(sub < txt, "directories sort first, the same as a listing");
    assert!(line.contains(r#""n":"sub","d":true,"i":"folder""#));
    assert!(line.contains(r#""n":"a.txt","d":false"#));
}

#[test]
fn a_peek_names_its_directory_device_and_writability() {
    let d = TestDir::new("peekdev");
    d.file("a.txt", "body");
    let (mime, icons) = tables();
    let path = d.path().to_string_lossy().to_string();
    let line = peek_line(&path, 10, false, names(false), "", &mime, &icons);
    assert!(
        line.contains(&format!(r#""v":{},"w":true,"#, dev_of(d.path()))),
        "got {}",
        line
    );
    std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
    let locked = peek_line(&path, 10, false, names(false), "", &mime, &icons);
    std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    unsafe extern "C" {
        fn geteuid() -> u32;
    }
    // Root passes access(2) on a 0555 directory, so only a non-root run can see it read-only.
    if unsafe { geteuid() } != 0 {
        assert!(
            locked.contains(r#""w":false,"#),
            "a read-only directory says so: {}",
            locked
        );
    }
}

#[test]
fn hidden_follows_the_same_rule_a_listing_uses() {
    let d = TestDir::new("peekhidden");
    d.file("visible.txt", "");
    d.file(".secret", "");
    let (mime, icons) = tables();
    let shown = peek_line(
        &d.path().to_string_lossy(),
        10,
        false,
        names(false),
        "",
        &mime,
        &icons,
    );
    assert!(!shown.contains(".secret"));
    assert!(shown.contains(r#""hidden":false"#));
    let all = peek_line(
        &d.path().to_string_lossy(),
        10,
        true,
        names(false),
        "",
        &mime,
        &icons,
    );
    assert!(all.contains(".secret"));
    assert!(
        all.contains(r#""hidden":true"#),
        "the two replies differ in the field that tells them apart"
    );
}

#[test]
fn hidden_last_orders_a_peek_like_the_listing_it_sits_beside() {
    let d = TestDir::new("peekhiddenlast");
    d.file("notes.md", "");
    d.file(".cache", "");
    let (mime, icons) = tables();
    let off = peek_line(
        &d.path().to_string_lossy(),
        10,
        true,
        names(false),
        "",
        &mime,
        &icons,
    );
    let cache = off.find(r#""n":".cache""#).expect("the dotfile row");
    let notes = off.find(r#""n":"notes.md""#).expect("the visible row");
    assert!(
        cache < notes,
        "off keeps today's dotfiles-first order: {}",
        off
    );
    let on = peek_line(
        &d.path().to_string_lossy(),
        10,
        true,
        names(true),
        "",
        &mime,
        &icons,
    );
    let cache = on.find(r#""n":".cache""#).expect("the dotfile row");
    let notes = on.find(r#""n":"notes.md""#).expect("the visible row");
    assert!(
        notes < cache,
        "on keeps every dotfile last, like the listing: {}",
        on
    );
}

#[test]
fn a_directory_that_cannot_be_read_is_never_an_error_but_says_it_failed() {
    let d = TestDir::new("peekmissing");
    let (mime, icons) = tables();
    let line = peek_line(
        &d.join("never-existed").to_string_lossy(),
        10,
        false,
        names(false),
        "",
        &mime,
        &icons,
    );
    assert!(
        line.starts_with(r#"{"t":"peeked""#),
        "still an answer and not an error: {}",
        line
    );
    // A refusal is still a reply to one of the two askers, so it carries the flag too.
    assert!(
        line.contains(r#""hidden":false"#),
        "a refusal is still a reply to a request: {}",
        line
    );
    assert!(line.contains(r#""n":0"#));
    assert!(
        line.contains(r#""failed":true"#),
        "a column that could not look says so: {}",
        line
    );
    assert!(
        !line.contains(r#""mode":"#),
        "nothing to stat, so no mode is claimed: {}",
        line
    );
    assert!(line.ends_with(r#""rows":[]}"#));
}

#[test]
fn a_count_of_zero_tells_a_folder_a_file_and_nothing_apart_without_rows() {
    let d = TestDir::new("peekkind");
    let file = d.file("a.txt", "x");
    d.file("b.txt", "y");
    let (mime, icons) = tables();
    let ask = |path: &std::path::Path| {
        peek_line(
            &path.to_string_lossy(),
            0,
            true,
            names(false),
            "",
            &mime,
            &icons,
        )
    };
    let folder = ask(d.path());
    assert!(
        folder.contains(r#""n":3"#)
            && folder.ends_with(r#""rows":[]}"#)
            && !folder.contains(r#""failed""#),
        "a folder counts and lists nothing: {}",
        folder
    );
    // A scan of a file fails, and the stat that outlived it carries the regular-file type bits.
    let named = ask(&file);
    let mode: u32 = named
        .split(r#""mode":"#)
        .nth(1)
        .and_then(|rest| rest.split(|c: char| !c.is_ascii_digit()).next())
        .and_then(|digits| digits.parse().ok())
        .expect("a file's mode");
    assert!(
        named.contains(r#""failed":true"#) && mode & 0o170000 == 0o100000,
        "a file is a failed peek of a regular mode: {}",
        named
    );
    assert!(
        !ask(&d.join("never-existed")).contains(r#""mode":"#),
        "nothing there claims no mode"
    );
}

#[test]
fn an_empty_directory_and_an_unreadable_one_are_two_different_answers() {
    let empty = TestDir::new("peekempty");
    let locked = TestDir::new("peeklocked");
    let inner = locked.dir("noread");
    // Write and enter, never read: opendir is refused while stat still answers.
    std::fs::set_permissions(&inner, std::fs::Permissions::from_mode(0o300)).unwrap();
    let (mime, icons) = tables();

    // The sandbox marker is a dotfile, so hidden false makes this directory look empty.
    let empty_line = peek_line(
        &empty.path().to_string_lossy(),
        10,
        false,
        names(false),
        "",
        &mime,
        &icons,
    );
    let locked_line = peek_line(
        &inner.to_string_lossy(),
        10,
        false,
        names(false),
        "",
        &mime,
        &icons,
    );

    assert!(empty_line.contains(r#""n":0"#), "got {}", empty_line);
    assert!(locked_line.contains(r#""n":0"#), "got {}", locked_line);
    assert!(
        !empty_line.contains(r#""failed""#),
        "an empty directory is not a failure: {}",
        empty_line
    );
    assert!(
        locked_line.contains(r#""failed":true"#),
        "got {}",
        locked_line
    );
    // 0o40300: the file-type bits plus write and execute, which is what the stat still answers.
    assert!(
        locked_line.contains(r#""mode":16576"#),
        "the mode the pane draws: {}",
        locked_line
    );

    std::fs::set_permissions(&inner, std::fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn the_row_count_is_capped_while_the_total_still_tells_the_truth() {
    let d = TestDir::new("peekcap");
    for i in 0..12 {
        d.file(&format!("f{:03}.txt", i), "");
    }
    let (mime, icons) = tables();
    let line = peek_line(
        &d.path().to_string_lossy(),
        5,
        false,
        names(false),
        "",
        &mime,
        &icons,
    );
    assert!(
        line.contains(r#""n":12"#),
        "the total is the whole directory: {}",
        line
    );
    assert_eq!(
        line.matches(r#""d":"#).count(),
        5,
        "only five rows were asked for"
    );
}

#[test]
fn focused_peek_keeps_a_late_directory_visible_without_expanding_the_window() {
    let d = TestDir::new("peekfocus");
    for i in 0..20 {
        d.dir(&format!("d{:02}", i));
    }
    let (mime, icons) = tables();
    for focus in ["d00", "d10", "d19"] {
        let line = peek_line(
            &d.path().to_string_lossy(),
            5,
            false,
            names(false),
            focus,
            &mime,
            &icons,
        );
        assert!(line.contains(&format!(r#""n":"{}""#, focus)), "{}", line);
        assert_eq!(line.matches(r#""d":"#).count(), 5);
    }
    let initial = peek_line(
        &d.path().to_string_lossy(),
        5,
        false,
        names(false),
        "",
        &mime,
        &icons,
    );
    let missing = peek_line(
        &d.path().to_string_lossy(),
        5,
        false,
        names(false),
        "gone",
        &mime,
        &icons,
    );
    assert_eq!(missing, initial);
    let zero = peek_line(
        &d.path().to_string_lossy(),
        0,
        false,
        names(false),
        "d19",
        &mime,
        &icons,
    );
    assert!(zero.ends_with(r#""rows":[]}"#));
}
