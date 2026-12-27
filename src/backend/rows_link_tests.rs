use super::tests::dbs;
use super::*;

#[test]
fn a_symlink_to_a_directory_keeps_d_false_and_gains_the_folder_icon() {
    let (mime, icons, aliases, thumbs, mut kinds) = dbs();
    let mut l = Listing::new();
    l.push("linkdir", false);
    let metas = vec![Meta {
        ino: None,
        birth: None,
        size: 1,
        mtime: 2,
        mode: 0o120777,
        target_is_dir: true,
        target: String::new(),
        dev: 0,
        watch: None,
    }];
    let line = rows_line(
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
        line.contains(r#""d":false"#),
        "d describes the link: {}",
        line
    );
    assert!(
        line.contains(r#""i":"folder""#),
        "the icon describes the target: {}",
        line
    );
}

#[test]
fn only_a_symlink_carries_its_target_and_a_plain_row_carries_no_l_at_all() {
    let (mime, icons, aliases, thumbs, mut kinds) = dbs();
    let mut l = Listing::new();
    l.push("shell", false);
    l.push("notes.txt", false);
    let metas = vec![
        Meta {
            ino: None,
            birth: None,
            size: 18,
            mtime: 2,
            mode: 0o120777,
            target_is_dir: true,
            target: "/usr/share/omarchy".to_string(),
            dev: 0,
            watch: None,
        },
        Meta {
            ino: None,
            birth: None,
            size: 4,
            mtime: 5,
            mode: 33188,
            target_is_dir: false,
            target: String::new(),
            dev: 0,
            watch: None,
        },
    ];
    let line = rows_line(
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
        line.contains(r#""n":"shell","d":false"#),
        "d still describes the link: {}",
        line
    );
    assert!(
        line.contains(r#""l":"/usr/share/omarchy""#),
        "the link carries its target: {}",
        line
    );
    assert_eq!(
        line.matches(r#""l":"#).count(),
        1,
        "the plain row carries no l: {}",
        line
    );
}

#[test]
fn a_target_with_a_quote_in_it_is_escaped_like_every_other_field() {
    let (mime, icons, aliases, thumbs, mut kinds) = dbs();
    let mut l = Listing::new();
    l.push("odd", false);
    let metas = vec![Meta {
        ino: None,
        birth: None,
        size: 1,
        mtime: 2,
        mode: 0o120777,
        target_is_dir: false,
        target: "say \"hi\"/two\nlines".to_string(),
        dev: 0,
        watch: None,
    }];
    let line = rows_line(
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
    assert_eq!(
        line.lines().count(),
        1,
        "a newline in a target stays on one line: {}",
        line
    );
    assert!(line.contains(r#""l":"say \"hi\"/two\nlines""#), "{}", line);
}
