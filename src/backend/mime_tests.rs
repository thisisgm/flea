use super::*;

// Sample input, rows copied from /usr/share/mime/globs2: "weight:type:glob", with an optional 4th flag field.
const GLOB_ROWS: &str = concat!(
    "50:image/jpeg:*.jpg\n",
    "50:image/jpeg:*.jpeg\n",
    "50:text/plain:*.txt\n",
    "50:video/mp4:*.mp4\n",
    "50:application/pdf:*.pdf\n",
    "50:application/x-compressed-tar:*.tar.gz\n",
    "50:application/gzip:*.gz\n",
    "50:text/x-makefile:makefile\n",
);

// A fixture database rather than this box's own, because update-mime-database merges /usr/share/mime/packages and an installed application can add or reassign a glob.
fn db() -> Db {
    Db::from_str(GLOB_ROWS)
}

#[test]
fn simple_extensions_resolve() {
    let d = db();
    assert_eq!(d.lookup("holiday.jpg"), Some("image/jpeg"));
    assert_eq!(d.lookup("notes.txt"), Some("text/plain"));
    assert_eq!(d.lookup("clip.mp4"), Some("video/mp4"));
    assert_eq!(d.lookup("paper.pdf"), Some("application/pdf"));
}

#[test]
fn the_longer_extension_wins() {
    let d = db();
    assert_eq!(
        d.lookup("archive.tar.gz"),
        Some("application/x-compressed-tar")
    );
    assert_ne!(d.lookup("archive.tar.gz"), d.lookup("blob.gz"));
}

#[test]
fn matching_ignores_case() {
    let d = db();
    assert_eq!(d.lookup("HOLIDAY.JPG"), Some("image/jpeg"));
}

#[test]
fn literal_names_resolve_without_an_extension() {
    let d = db();
    assert_eq!(d.lookup("makefile"), Some("text/x-makefile"));
}

#[test]
fn an_unknown_extension_is_none_not_a_guess() {
    let d = db();
    assert_eq!(d.lookup("thing.zzzznotreal"), None);
    assert_eq!(d.lookup("noextension"), None);
}

#[test]
fn a_dotfile_is_not_an_extension() {
    let d = db();
    assert_eq!(d.lookup(".bashrc"), None);
    assert_eq!(d.lookup(".jpg"), None);
}

#[test]
fn the_cs_flag_is_a_field_not_part_of_the_glob() {
    let text = concat!(
        "50:image/jpeg:*.jpg\n",
        "50:text/x-c++src:*.C:cs\n",
        "50:text/x-c++src:*.C\n",
        "50:text/x-csrc:*.c:cs\n",
        "50:text/x-csrc:*.c\n",
    );
    let d = Db::from_str(text);
    assert_eq!(d.lookup("foo.c"), Some("text/x-csrc"));
    assert_eq!(d.lookup("foo.C"), Some("text/x-c++src"));
    assert_eq!(d.lookup("HOLIDAY.JPG"), Some("image/jpeg"));
}

#[test]
fn a_non_ascii_name_resolves_instead_of_panicking() {
    let d = db();
    assert_eq!(d.lookup("caf\u{e9}.txt"), Some("text/plain"));
    assert_eq!(d.lookup("\u{5199}\u{771f}.jpg"), Some("image/jpeg"));
}

#[test]
fn a_name_that_grows_when_lowercased_still_resolves() {
    let d = db();
    // U+0130 lowercases to two code points, so the lowered copy is a byte longer than the name.
    assert_eq!(d.lookup("\u{130}.txt"), Some("text/plain"));
}

// Issue 89, nixfred: a search row is a path relative to the base, and the by-name globs are keyed
// on bare names, so a nested Makefile read as Data while the same file listed directly did not.
#[test]
fn a_row_below_the_base_is_looked_up_by_its_own_name() {
    let d = db();
    assert_eq!(
        d.lookup("src/Makefile"),
        d.lookup("Makefile"),
        "the by-name glob is keyed on the name"
    );
    assert_eq!(
        d.lookup("src/notes.txt"),
        Some("text/plain"),
        "and a suffix below the base still resolves"
    );
    // A dot in a directory component is not this file's extension, and a leading dot below the
    // base is a hidden file the same as one at the top, which an offset-zero test used to miss.
    assert_eq!(
        d.lookup("v1.2/notes"),
        None,
        "a directory's own dot offers no suffix"
    );
    assert_eq!(
        d.lookup("src/.jpg"),
        None,
        "a hidden file below the base is still hidden"
    );
    assert_eq!(
        d.lookup("v1.2/holiday.jpg"),
        Some("image/jpeg"),
        "and the real suffix is still read"
    );
}

#[test]
fn a_missing_database_is_empty_not_a_panic() {
    let d = Db::from_str("");
    assert_eq!(d.lookup("holiday.jpg"), None);
}

#[test]
fn dxf_falls_back_when_globs_miss_or_claim_octet_stream() {
    let d = db();
    assert_eq!(d.lookup("plan.dxf"), Some("image/vnd.dxf"));
    assert_eq!(d.lookup("PLAN.DXF"), Some("image/vnd.dxf"));
    assert_eq!(d.lookup("dir/plan.Dxf"), Some("image/vnd.dxf"));
    assert_eq!(d.lookup(".dxf"), None);
    let octet = Db::from_str("50:application/octet-stream:*.dxf\n");
    assert_eq!(octet.lookup("plan.dxf"), Some("image/vnd.dxf"));
}

// The only test here that reads this box's own database, and it asserts that a real globs2 parses into answers, never which answer.
#[test]
fn the_live_database_parses_into_answers() {
    let d = Db::load();
    assert!(d.lookup("notes.txt").is_some());
    assert!(d.lookup("holiday.jpg").is_some());
    assert_eq!(d.lookup("thing.zzzznotreal"), None);
}

#[test]
fn partial_user_table_keeps_system_types_and_respects_weight_and_precedence() {
    let user = "50:application/x-abc689:*.abc689\n50:text/x-user-tie:*.tie\n40:text/x-user-light:*.heavy\n";
    let system = "50:image/png:*.png\n50:text/x-sys-tie:*.tie\n80:text/x-sys-heavy:*.heavy\n";
    let db = Db::from_sources([user, system]);
    assert_eq!(db.lookup("doc.abc689"), Some("application/x-abc689"));
    assert_eq!(db.lookup("photo.png"), Some("image/png"));
    assert_eq!(db.lookup("same.tie"), Some("text/x-user-tie"));
    assert_eq!(db.lookup("win.heavy"), Some("text/x-sys-heavy"));
}

#[test]
fn kelvin_sign_in_whole_name_beats_the_suffix() {
    assert_whole_name_beats_suffix("CMakeLists.txt", "CMa\u{212a}eLists.txt");
    assert_whole_name_beats_suffix("k.txt", "\u{212a}.txt");
    let literal = format!("{}k.txt", "a".repeat(57));
    let name = format!("{}\u{212a}.txt", "a".repeat(57));
    assert_eq!((name.len(), literal.len()), (64, 62));
    assert_whole_name_beats_suffix(&literal, &name);
}

#[test]
fn dotted_whole_name_mask_keeps_ascii_matches_and_rejects_misses() {
    assert_whole_name_beats_suffix("CMakeLists.txt", "CMakeLists.txt");
    let db = Db::from_str("50:text/x-cmake:CMakeLists.txt\n");
    assert!(db.may_be_dotted_whole_name("CMakeLists.txt"));
    assert!(!db.may_be_dotted_whole_name("XMakeLists.txt"));
    assert!(!db.may_be_dotted_whole_name("CMakeList.txt"));
    assert!(!db.may_be_dotted_whole_name("CMakeLists.jpg"));
    assert!(!db.may_be_dotted_whole_name(""));
    let suffix_only = Db::from_str("50:text/plain:*.txt\n50:text/x-makefile:Makefile\n");
    assert!(!suffix_only.may_be_dotted_whole_name("\u{212a}.txt"));
}

#[test]
fn dotted_whole_name_mask_handles_long_and_unicode_globs() {
    for len in [63, 64, 65] {
        let literal = format!("{}.txt", "A".repeat(len - 4));
        assert_whole_name_beats_suffix(&literal, &literal.to_ascii_lowercase());
        let db = Db::from_str(&format!("50:text/x-literal:{literal}\n"));
        assert_eq!(db.may_be_dotted_whole_name("z.txt"), len >= 64);
    }
    assert_whole_name_beats_suffix("\u{130}.txt", "i\u{307}.txt");
    let unicode = Db::from_str("50:text/x-literal:\u{e9}.txt\n");
    assert!(unicode.may_be_dotted_whole_name("z.txt"));
}

#[test]
fn cs_suffix_mask_handles_long_and_unicode_globs() {
    for len in [63, 64, 65] {
        let suffix = format!(".{}", "A".repeat(len - 1));
        let db = Db::from_str(&format!(
            "50:text/x-exact:*{suffix}:cs\n50:text/plain:*{suffix}\n"
        ));
        assert!(db.may_be_cs_suffix(&suffix));
        assert_eq!(db.may_be_cs_suffix(".txt"), len >= 64);
        for (name, expected) in [
            (format!("file{suffix}"), "text/x-exact"),
            (format!("file{}", suffix.to_ascii_lowercase()), "text/plain"),
        ] {
            assert_eq!(db.lookup(&name), Some(expected));
        }
    }
    let unicode = Db::from_str("50:text/x-exact:*.\u{c9}:cs\n50:text/plain:*.\u{e9}\n");
    assert!(unicode.may_be_cs_suffix(".txt"));
    assert_eq!(unicode.lookup("x.\u{c9}"), Some("text/x-exact"));
    assert_eq!(unicode.lookup("x.\u{e9}"), Some("text/plain"));
}

#[test]
fn with_lower_handles_the_stack_buffer_boundary() {
    for len in [255, 256, 257] {
        let lower_ascii = "a".repeat(len);
        with_lower(&lower_ascii, |lower| {
            assert!(std::ptr::eq(lower, lower_ascii.as_str()));
        });
        for name in [
            format!("{}A", "a".repeat(len - 1)),
            format!("{}\u{130}", "a".repeat(len - 2)),
        ] {
            with_lower(&name, |lower| assert_eq!(lower, name.to_lowercase()));
        }
    }
}

fn assert_whole_name_beats_suffix(glob: &str, name: &str) {
    let db = Db::from_str(&format!("50:text/plain:*.txt\n50:text/x-cmake:{glob}\n"));
    assert_eq!(db.lookup(name), Some("text/x-cmake"), "{name}");
}
