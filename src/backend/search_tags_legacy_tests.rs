use super::*;
use crate::backend::tags;

#[test]
fn a_tag_term_keeps_only_files_carrying_it() {
    let d = TestDir::new("tagsearch");
    d.file("holiday.jpg", "");
    d.file("notes.txt", "");
    tags::write_names(&d.join("holiday.jpg"), &["Red".to_string()]).unwrap();
    let (l, _) = walk_all(root(&d), "tag:Red", false);
    assert_eq!(names(&l), ["holiday.jpg"]);
}

#[test]
fn a_tag_term_combines_with_the_fuzzy_text_and_ignores_case() {
    let d = TestDir::new("tagcombo");
    d.file("holiday.jpg", "");
    d.file("red-herring.jpg", "");
    tags::write_names(&d.join("holiday.jpg"), &["Red".to_string()]).unwrap();
    let (l, _) = walk_all(root(&d), "TAG:red holiday", false);
    assert_eq!(names(&l), ["holiday.jpg"]);
    // red-herring.jpg fuzzy-matches "herring" but carries no Red tag, so the tag half refuses it.
    let (none, _) = walk_all(root(&d), "TAG:red herring", false);
    assert!(none.len() == 0);
}

#[test]
fn a_tag_query_splits_terms_from_text() {
    assert_eq!(
        split_query("tag:Red holiday snaps"),
        (vec!["red".to_string()], "holiday snaps".to_string())
    );
    assert_eq!(
        split_query("dwnhelp"),
        (Vec::<String>::new(), "dwnhelp".to_string())
    );
    assert_eq!(
        split_query("tag:"),
        (Vec::<String>::new(), "tag:".to_string())
    );
}

#[test]
fn a_foreign_non_ascii_tag_matches_in_any_case() {
    let d = TestDir::new("tagforeigncase");
    d.file("holiday.jpg", "");
    d.file("notes.txt", "");
    tags::write_names(&d.join("holiday.jpg"), &["\u{c4}rger".to_string()]).unwrap();
    let (lower, _) = walk_all(root(&d), "tag:\u{e4}rger", false);
    assert_eq!(names(&lower), ["holiday.jpg"]);
    let (upper, _) = walk_all(root(&d), "tag:\u{c4}RGER", false);
    assert_eq!(names(&upper), ["holiday.jpg"]);
}

#[test]
fn a_tagged_file_with_a_non_utf8_name_is_still_found() {
    use std::os::unix::ffi::OsStrExt;
    let d = TestDir::new("tagnonutf8");
    let path = d.path().join(std::ffi::OsStr::from_bytes(b"bad\xff.jpg"));
    std::fs::write(&path, "").unwrap();
    tags::write_names(&path, &["Red".to_string()]).unwrap();
    let (l, _) = walk_all(root(&d), "tag:Red", false);
    assert_eq!(
        l.len(),
        1,
        "the tag is read at the entry's own path, never at a lossy copy of its name"
    );
}

#[test]
fn a_folder_whose_name_is_not_utf8_is_descended() {
    use std::os::unix::ffi::OsStrExt;
    let d = TestDir::new("dirnonutf8");
    let folder = d.path().join(std::ffi::OsStr::from_bytes(b"bad\xffdir"));
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("bench.txt"), "").unwrap();
    let (l, s) = walk_all(root(&d), "bench", false);
    assert_eq!(
        names(&l),
        [
            flea::bytename::path_text(std::path::Path::new(std::ffi::OsStr::from_bytes(
                b"bad\xffdir/bench.txt"
            )))
            .into_owned()
        ],
        "the folder is read at its own path, never at a lossy copy of its name"
    );
    assert_eq!(s.scanned, 2);
}

#[test]
fn tag_reads_ride_bounded_chunks_not_one_call_per_entry() {
    crate::backend::iomount::test_reset();
    let d = TestDir::new("tagbound");
    d.dir("sub");
    d.file("sub/holiday.jpg", "");
    d.file("notes.txt", "");
    tags::write_names(&d.join("sub/holiday.jpg"), &["Red".to_string()]).unwrap();
    let (l, _) = walk_all(root(&d), "tag:Red", false);
    assert_eq!(names(&l), ["sub/holiday.jpg"]);
    assert_eq!(
        crate::backend::iomount::test_calls(),
        4,
        "root and sub each cost the name read plus one chunk, never one per entry"
    );
}
