use super::{answered_status, install_kind, installed_from, package_facts, say, PackageFacts};
use super::{OPR_PACKAGE, RELEASE_PACKAGE, SOURCES};

const LOCAL_QI: &str =
    "Name            : flea\nVersion         : 0.3.4-1\nPackager        : Unknown Packager\n\
    Build Date      : Wed Sep 23 12:40:50 2026\nInstall Script  : No\nValidated By    : None\n";

#[test]
fn the_local_query_reads_as_its_package_build_and_no_signature() {
    assert_eq!(
        package_facts(LOCAL_QI),
        PackageFacts {
            package: "flea 0.3.4-1".to_owned(),
            built: "Wed Sep 23 12:40:50 2026".to_owned(),
            signed: false
        }
    );
}

#[test]
fn a_former_binary_package_is_local() {
    assert_eq!(say(&installed_from("flea-bin", false)), "Local package");
}

#[test]
fn the_kind_the_update_row_reads_is_the_same_one() {
    let answer = answered_status("unchecked release 0.3.4-1 -");
    assert_eq!(
        format!("{}|{}", answer.kind, install_kind("flea-bin", false)),
        "release|release"
    );
}

#[test]
fn the_signed_opr_flea_keeps_the_board_words() {
    assert_eq!(
        say(&installed_from("flea", true)),
        "Omarchy Package Repository"
    );
}

#[test]
fn the_same_name_unsigned_is_a_local_build() {
    assert_eq!(say(&installed_from("flea", false)), "Local package");
}

#[test]
fn a_former_git_package_is_local_even_when_signed() {
    assert_eq!(say(&installed_from("flea-git", false)), "Local package");
    assert_eq!(say(&installed_from("flea-git", true)), "Local package");
    assert_eq!(say(&installed_from("flea-bin", true)), "Local package");
}

#[test]
fn any_other_owner_is_somebody_elses_package() {
    assert_eq!(say(&installed_from("flea-custom", true)), "Local package");
}

#[test]
fn no_owner_is_not_from_a_package() {
    assert_eq!(say(&installed_from("", false)), "Not from a package");
}

#[test]
fn validated_by_is_read_as_the_package_checker_reads_it() {
    let read = |text: &str| package_facts(text).signed;
    assert!(read("Validated By    : SHA-256 Sum  Signature\n"));
    assert!(!read("Validated By    : SHA-256 Sum\n"));
    assert!(!read(
        "Description     : Signature\nValidated By    : None\n"
    ));
}

#[test]
fn a_failed_query_is_an_empty_answer() {
    assert_eq!(package_facts(""), PackageFacts::default());
}

// Sample input: const OPR_PACKAGE: &str = "flea";
fn const_str<'a>(src: &'a str, name: &str) -> Option<&'a str> {
    let marker = format!("const {name}: &str = \"");
    let start = src.find(&marker)? + marker.len();
    let end = src[start..].find('"')?;
    Some(&src[start..start + end])
}

#[test]
fn the_package_names_match_the_updater() {
    assert_eq!(
        Some(OPR_PACKAGE),
        const_str(include_str!("../update/package.rs"), "OPR_PACKAGE")
    );
    assert_eq!(
        Some(RELEASE_PACKAGE),
        const_str(include_str!("../update/package.rs"), "RELEASE_PACKAGE")
    );
}

#[test]
fn one_sentence_for_each_existing_provenance_kind() {
    let src = include_str!("../update/mod.rs");
    // Sample input: Kind::PacmanNightly => "pacman_nightly",
    let mut words: Vec<&str> = src
        .lines()
        .filter(|line| line.contains("Kind::") && line.contains("=> \""))
        .filter_map(|line| line.split('"').nth(1))
        .collect();
    words.sort_unstable();
    assert_eq!(
        words,
        [
            "local",
            "opr",
            "pacman_nightly",
            "release",
            "standalone",
            "unowned"
        ]
    );
    let package_src = include_str!("../update/package.rs");
    let nightly = const_str(package_src, "NIGHTLY_PACKAGE").unwrap();
    assert_eq!(nightly, "flea-nightly");
    assert_eq!(install_kind(nightly, false), "local");
    assert_eq!(say(&installed_from(nightly, false)), "Local package");
    assert_eq!(install_kind("", false), "unowned");
    assert_eq!(say(&installed_from("", false)), "Not from a package");
    let mut mapped: Vec<&str> = words
        .iter()
        .map(|word| match *word {
            "pacman_nightly" => install_kind(nightly, false),
            "standalone" => install_kind("", false),
            word => word,
        })
        .collect();
    mapped.sort_unstable();
    mapped.dedup();
    let mut keys: Vec<&str> = SOURCES.iter().map(|(word, _)| *word).collect();
    keys.sort_unstable();
    assert_eq!(keys, mapped);
}

#[test]
fn language_rows_show_the_roster_with_only_the_active_locale_checked() {
    use super::{find, language_rows, Kind, Row, Text};
    use crate::i18n::{I18n, Paths};

    let root = crate::backend::testdir::TestDir::new("language-rows");
    for code in ["en", "de", "ja"] {
        std::fs::create_dir_all(root.join(&format!("catalogs/{code}"))).unwrap();
        root.file(&format!("catalogs/{code}/flea.json"), "{}");
    }
    let catalog = I18n::load_with_session(
        Paths {
            omarchy: root.join("omarchy"),
            language_file: root.join("language"),
            catalogs: vec![root.join("catalogs")],
        },
        vec![("LANG".into(), "de_DE.UTF-8".into())],
    );
    assert_eq!(catalog.language(), "de");
    let rows = language_rows(&catalog);
    assert_eq!(
        rows[0],
        Row::action("backAbout", "settings.section.about", "", Text::Empty)
    );
    assert_eq!(rows[1], Row::group("settings.about.group_language"));
    assert_eq!(rows.len(), 2 + catalog.roster().len());
    for (row, locale) in rows[2..].iter().zip(catalog.roster()) {
        assert_eq!(row.kind, Kind::Check);
        assert_eq!(row.id, format!("language:{}", locale.code));
        assert_eq!(row.label, Text::data(locale.name.clone()));
        assert_eq!(row.value, Text::data(locale.code.clone()));
        assert_ne!(row.label, row.value);
    }
    assert_eq!(find(&rows, "language:de").label, Text::data("Deutsch"));
    assert_eq!(
        find(&rows, "language:ja").label,
        Text::data("\u{65e5}\u{672c}\u{8a9e}")
    );
    let checked: Vec<_> = rows
        .iter()
        .filter(|r| r.on)
        .map(|r| r.id.as_str())
        .collect();
    assert_eq!(checked, ["language:de"]);
}
