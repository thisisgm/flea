use super::tests::dbs;
use super::*;

#[test]
fn a_newline_in_a_name_stays_on_one_line() {
    let mut l = Listing::new();
    l.push("two\nlines.txt", false);
    let metas = vec![Meta {
        ino: None,
        birth: None,
        size: 1,
        mtime: 2,
        mode: 3,
        target_is_dir: false,
        target: String::new(),
        dev: 0,
        watch: None,
    }];
    let (mime, icons, aliases, thumbs, mut kinds) = dbs();
    let s = rows_line(
        std::path::Path::new("/nonexistent"),
        &l,
        &metas,
        crate::backend::rows::Window { start: 0, ms: 0.0 },
        crate::backend::rows::Services {
            mime: &mime,
            icons: &icons,
            aliases: &aliases,
            thumbs: &thumbs,
            kinds: &mut kinds,
        },
    );
    assert_eq!(s.lines().count(), 1);
    assert!(s.contains(r#""n":"two\nlines.txt""#));
}

#[test]
fn identical_kinds_share_one_dictionary_entry() {
    let mut l = Listing::new();
    l.push("a.txt", false);
    l.push("b.txt", false);
    let metas = vec![
        Meta {
            ino: None,
            birth: None,
            size: 1,
            mtime: 2,
            mode: 3,
            target_is_dir: false,
            target: String::new(),
            dev: 0,
            watch: None,
        },
        Meta {
            ino: None,
            birth: None,
            size: 4,
            mtime: 5,
            mode: 6,
            target_is_dir: false,
            target: String::new(),
            dev: 0,
            watch: None,
        },
    ];
    let (mime, icons, aliases, thumbs, mut kinds) = dbs();
    let s = rows_line(
        std::path::Path::new("/nonexistent"),
        &l,
        &metas,
        crate::backend::rows::Window { start: 0, ms: 0.0 },
        crate::backend::rows::Services {
            mime: &mime,
            icons: &icons,
            aliases: &aliases,
            thumbs: &thumbs,
            kinds: &mut kinds,
        },
    );
    assert!(
        s.contains(r#""kinds":["Plain Text Document"]"#),
        "two rows of one type share one entry: {}",
        s
    );
    assert_eq!(
        s.matches(r#""k":0"#).count(),
        2,
        "both rows point at that one index: {}",
        s
    );
}

#[test]
fn a_type_nothing_can_describe_reads_as_data_and_never_as_an_icon_name() {
    let mut l = Listing::new();
    l.push("thing.zzzznotreal", false);
    let metas = vec![Meta {
        ino: None,
        birth: None,
        size: 1,
        mtime: 2,
        mode: 0o100644,
        target_is_dir: false,
        target: String::new(),
        dev: 0,
        watch: None,
    }];
    let (mime, icons, aliases, thumbs, mut kinds) = dbs();
    let s = rows_line(
        std::path::Path::new("/nonexistent"),
        &l,
        &metas,
        crate::backend::rows::Window { start: 0, ms: 0.0 },
        crate::backend::rows::Services {
            mime: &mime,
            icons: &icons,
            aliases: &aliases,
            thumbs: &thumbs,
            kinds: &mut kinds,
        },
    );
    // No glob matches, so there is no type to describe. The icon ladder still falls to
    // text-x-generic, but the Kind must not claim the row is text, and must not leak an
    // internal icon name into a human column; see the preview column's Unsupported state.
    assert!(
        s.contains(r#""kinds":["Data"]"#),
        "an unresolved type reads as Data: {}",
        s
    );
    assert!(!s.contains(r#""kinds":["text-x-generic"]"#));
    assert!(
        s.contains(r#""i":"text-x-generic""#),
        "the icon itself is unchanged"
    );
}

#[test]
fn a_control_character_in_a_name_is_escaped() {
    let mut l = Listing::new();
    l.push("bell\u{7}tab\ttwo\nlines", false);
    let metas = vec![Meta {
        ino: None,
        birth: None,
        size: 1,
        mtime: 2,
        mode: 3,
        target_is_dir: false,
        target: String::new(),
        dev: 0,
        watch: None,
    }];
    let (mime, icons, aliases, thumbs, mut kinds) = dbs();
    let s = rows_line(
        std::path::Path::new("/nonexistent"),
        &l,
        &metas,
        crate::backend::rows::Window { start: 0, ms: 0.0 },
        crate::backend::rows::Services {
            mime: &mime,
            icons: &icons,
            aliases: &aliases,
            thumbs: &thumbs,
            kinds: &mut kinds,
        },
    );
    assert_eq!(s.lines().count(), 1);
    assert!(s.contains(r#""n":"bell\u0007tab\ttwo\nlines""#));
}
