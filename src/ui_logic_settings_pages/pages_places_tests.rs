// The Places parts of tests/js/settings.js.
use super::super::rows::{focusable, Kind};
use super::super::test_support::say;
use super::*;
use crate::jsondoc::parse;

fn places(text: &str, home: &str) -> Vec<Row> {
    let data = parse(text).expect("fixture parses");
    places_rows(&State {
        home,
        ..State::new(&data)
    })
}

fn find<'a>(rows: &'a [Row], id: &str) -> &'a Row {
    rows.iter()
        .find(|row| row.id == id)
        .unwrap_or_else(|| panic!("no row {id}"))
}

#[test]
fn favorites_heading_carries_the_add_action() {
    let rows = places("{}", "");
    assert_eq!(say(&rows[0].label), "Favorites");
    assert_eq!(
        format!(
            "{}|{}|{}",
            rows[0].action,
            say(&rows[0].value),
            focusable(&rows[0])
        ),
        "addFavourite|Add This Folder|true"
    );
    assert!(!rows.iter().any(|row| row.kind == Kind::Hero));
}

#[test]
fn favourite_paths_read_as_written_and_keep_the_stored_value() {
    let homed = places(
        r#"{"places":{"favourites":[{"label":"Projects","path":"/home/gm/Projects"},
        {"label":"flea","path":"~/Documents/claude/flea"},{"label":"Archive","path":"/srv/archive"},
        {"label":"Sibling","path":"/home/gmx/s"}]}}"#,
        "/home/gm",
    );
    let first = find(&homed, "favourite:0");
    assert_eq!(
        format!("{}|{}", first.display, say(&first.value)),
        "~/Projects|/home/gm/Projects"
    );
    assert_eq!(
        find(&homed, "favourite:1").display,
        "~/Documents/claude/flea"
    );
    assert_eq!(find(&homed, "favourite:2").display, "/srv/archive");
    assert_eq!(say(&find(&homed, "favourite:2").value), "/srv/archive");
    assert_eq!(find(&homed, "favourite:3").display, "/home/gmx/s");
    let bare = places(
        r#"{"places":{"favourites":[{"label":"P","path":"/home/gm/P"}]}}"#,
        "",
    );
    assert_eq!(find(&bare, "favourite:0").display, "/home/gm/P");
    assert_eq!(find(&bare, "favourite:0").favourite, Some(0));
}

#[test]
fn malformed_favourites_name_their_fault() {
    let rows = places(
        r#"{"places":{"favourites":[7,{"label":" ","path":"/x"},{"label":"a","path":"rel"},
        {"label":"n","path":"smb://nas/share"},{"label":"z","path":"smb://"}]}}"#,
        "",
    );
    assert_eq!(say(&rows[1].label), "7");
    assert_eq!(say(&rows[1].error), "invalid favorite record");
    assert_eq!(say(&rows[2].error), "label needs visible text");
    assert_eq!(
        say(&rows[3].error),
        "use a full path, a path that starts with ~/, or a network address"
    );
    assert!(rows[4].error.is_empty());
    assert_eq!(rows[4].glyph, "network");
    assert_eq!(
        say(&rows[5].error),
        "use a full path, a path that starts with ~/, or a network address"
    );
    let missing = places(r#"{"places":{"favourites":[{"label":"q"}]}}"#, "");
    assert_eq!(say(&missing[1].error), "invalid path");
    let data = parse(r#"{"places":{"favourites":[{"label":"q","path":"/q"}]}}"#).unwrap();
    let statuses = [Text::data("not mounted")];
    let status = places_rows(&State {
        favourite_statuses: &statuses,
        ..State::new(&data)
    });
    assert_eq!(say(&status[1].error), "not mounted");
}

#[test]
fn sidebar_and_sizes_choices_read_legacy_leaves() {
    let rows = places("{}", "");
    assert_eq!(find(&rows, "places.sidebar").selected, "shown");
    assert_eq!(find(&rows, "places.sizesAndCounts").selected, "0");
    assert!(!find(&rows, "places.driveUsage").on);
    assert_eq!(
        say(&find(&rows, "places.driveUsage").label),
        "Show drive usage"
    );
    let sizes_idx = rows
        .iter()
        .position(|r| r.id == "places.sizesAndCounts")
        .unwrap();
    assert_eq!(rows[sizes_idx + 1].id, "places.driveUsage");
    assert!(find(&rows, "places.showUnmounted").on);
    assert!(
        find(
            &places(r#"{"places":{"driveUsage":true}}"#, ""),
            "places.driveUsage"
        )
        .on
    );
    let rows = places(
        r#"{"places":{"rail":"hidden","autoHide":true,"trashCount":true}}"#,
        "",
    );
    assert_eq!(find(&rows, "places.sidebar").selected, "auto");
    assert_eq!(find(&rows, "places.sizesAndCounts").selected, "2");
    let rows = places(r#"{"places":{"rail":"hidden","showRecent":true}}"#, "");
    assert_eq!(find(&rows, "places.sidebar").selected, "hidden");
    assert!(find(&rows, "places.showRecent").on);
}

#[test]
fn physical_devices_only_follows_unmounted_drives_and_ships_off() {
    let rows = places("{}", "");
    let at = |id: &str| rows.iter().position(|row| row.id == id).unwrap();
    assert_eq!(at("places.showUnmounted") + 1, at("places.physicalOnly"));
    let row = find(&rows, "places.physicalOnly");
    assert_eq!(
        (row.kind, say(&row.label).as_str(), row.on),
        (Kind::Check, "Show only physical devices", false)
    );
    assert!(
        find(
            &places(r#"{"places":{"physicalOnly":true}}"#, ""),
            "places.physicalOnly"
        )
        .on
    );
}

#[test]
fn sidebar_width_snaps_to_its_stops() {
    let rows = places("{}", "");
    let width = find(&rows, "places.sidebarWidth");
    assert_eq!(width.selected, "192");
    assert_eq!(say(&width.value), "192 px");
    assert_eq!(sidebar_width(Some(&parse("250").unwrap())), 256);
    assert_eq!(sidebar_width(Some(&parse("176").unwrap())), 160);
    assert_eq!(sidebar_width(Some(&parse("\"200\"").unwrap())), 192);
    assert_eq!(sidebar_width(None), 192);
}

#[test]
fn places_end_with_the_trash_sweep() {
    let rows = places("{}", "");
    let tail: Vec<String> = rows[rows.len() - 2..]
        .iter()
        .map(|r| say(&r.label))
        .collect();
    assert_eq!(tail, ["Trash", "Empty after 30 days"]);
    assert!(!find(&rows, "trashAutoEmpty").on);
    assert_eq!(say(&find(&rows, "trashAutoEmpty").caption), "permanently");
    assert!(find(&places(r#"{"trashAutoEmpty":true}"#, ""), "trashAutoEmpty").on);
}

// tests/js/settings.js: the two buttons that sat under the list are gone; only the heading carries Add.
#[test]
fn no_row_under_the_favourites_carries_an_action() {
    let rows = places(
        r#"{"places":{"favourites":[{"label":"Docs","path":"/fx/v/work/Docs"}]}}"#,
        "",
    );
    let actions: Vec<&str> = rows
        .iter()
        .filter(|row| !row.action.is_empty())
        .map(|row| row.action)
        .collect();
    assert_eq!(actions, ["addFavourite"]);
}

#[test]
fn hidden_drives_group_is_absent_when_empty_and_shows_when_populated() {
    let empty_rows = places("{}", "");
    assert!(
        !empty_rows.iter().any(|r| r.kind == Kind::HiddenDevice),
        "no hidden device rows when hiddenDevices is empty"
    );
    assert!(
        !empty_rows
            .iter()
            .any(|r| r.label == Text::Key("settings.group.hidden_devices")),
        "no Hidden Drives heading when hiddenDevices is empty"
    );

    let state_text = r#"{"places":{"hiddenDevices":[{"id":"partuuid:aaaa-0001","label":"WorkSSD"},{"id":"device:/dev/sdb1","label":"Backup"}]}}"#;
    let data = parse(state_text).unwrap();
    let rows = places_rows(&State::new(&data));
    let group_idx = rows
        .iter()
        .position(|r| r.label == Text::Key("settings.group.hidden_devices"))
        .expect("Hidden Drives heading present");
    let width_idx = rows
        .iter()
        .position(|r| r.id == "places.sidebarWidth")
        .unwrap();
    assert_eq!(
        group_idx,
        width_idx + 1,
        "Hidden Drives sits directly below Sidebar"
    );
    assert_eq!(rows[group_idx + 1].kind, Kind::HiddenDevice);
    assert_eq!(say(&rows[group_idx + 1].label), "WorkSSD");
    assert_eq!(rows[group_idx + 1].glyph, "drive");
    assert_eq!(say(&rows[group_idx + 1].value), "Show");
    assert!(focusable(&rows[group_idx + 1]));
    assert_eq!(say(&rows[group_idx + 2].label), "Backup");

    let edit = super::super::edit::activate("places", &rows[group_idx + 1], &data, 14);
    let super::super::edit::Edit::Patch(patch) = edit else {
        panic!("expected Patch, got {edit:?}");
    };
    let next = crate::uistate::patched(&data, &patch).unwrap();
    let next_rows = places_rows(&State::new(&next));
    let remaining: Vec<String> = next_rows
        .iter()
        .filter(|r| r.kind == Kind::HiddenDevice)
        .map(|r| say(&r.label))
        .collect();
    assert_eq!(remaining, ["Backup"]);

    let last_row = next_rows
        .iter()
        .find(|r| r.kind == Kind::HiddenDevice)
        .unwrap();
    let super::super::edit::Edit::Patch(patch2) =
        super::super::edit::activate("places", last_row, &next, 14)
    else {
        panic!("expected Patch");
    };
    let cleared = crate::uistate::patched(&next, &patch2).unwrap();
    let cleared_rows = places_rows(&State::new(&cleared));
    assert!(!cleared_rows.iter().any(|r| r.kind == Kind::HiddenDevice));
    assert!(!cleared_rows
        .iter()
        .any(|r| r.label == Text::Key("settings.group.hidden_devices")));
}

#[test]
fn duplicate_hidden_drive_names_receive_distinct_stable_disambiguators() {
    let state_text = concat!(
        r#"{"places":{"hiddenDevices":["#,
        r#"{"id":"partuuid:aaaa1111-2222-3333-4444-555566667777","label":"Backup"},"#,
        r#"{"id":"partuuid:bbbb1111-2222-3333-4444-555566667777","label":" backup "},"#,
        r#"{"id":"device:/dev/nvme0n1p4","label":"APPLE SSD AP1024Z"},"#,
        r#"{"id":"device:/dev/nvme0n1p5","label":"APPLE SSD AP1024Z"},"#,
        r#"{"id":"partuuid:cccc1111-2222-3333-4444-999988887777","label":"WorkSSD"}"#,
        r#"]}}"#,
    );
    let data = parse(state_text).unwrap();
    let rows = places_rows(&State::new(&data));
    let hidden: Vec<&Row> = rows
        .iter()
        .filter(|r| r.kind == Kind::HiddenDevice)
        .collect();
    assert_eq!(hidden.len(), 5);

    // Same tail8 -> falls back to distinct head8.
    assert_eq!(say(&hidden[0].label), "Backup");
    assert_eq!(say(&hidden[1].label), "backup");
    assert_eq!(say(&hidden[0].caption), "aaaa1111");
    assert_eq!(say(&hidden[1].caption), "bbbb1111");

    // Device paths use distinct basenames.
    assert_eq!(say(&hidden[2].caption), "nvme0n1p4");
    assert_eq!(say(&hidden[3].caption), "nvme0n1p5");

    // Unique name gets no extra disambiguator.
    assert!(hidden[4].caption.is_empty());

    // Search finds hidden drives by their disambiguator too.
    let i18n = super::super::test_support::english();
    let hits = super::super::search::search(&[(0, rows)], "nvme0n1p5", &i18n);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].hits.len(), 1);
}

#[test]
fn duplicate_hidden_drive_disambiguators_keep_namespace_on_tie_and_bound_long_mapper_paths() {
    let state_text = concat!(
        r#"{"places":{"hiddenDevices":["#,
        r#"{"id":"partuuid:01234567-89ab-cdef-0123-456789abcdef","label":"Backup"},"#,
        r#"{"id":"uuid:01234567-89ab-cdef-0123-456789abcdef","label":"Backup"},"#,
        r#"{"id":"device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool-vol-01","label":"Archive"},"#,
        r#"{"id":"device:/dev/mapper/corporate-lvm-volume-group-archive-storage-pool-vol-02","label":"Archive"},"#,
        r#"{"id":"partuuid:aaaa1111-1111-0000-0000-555566667777","label":"Middle"},"#,
        r#"{"id":"partuuid:aaaa1111-2222-0000-0000-555566667777","label":"Middle"}"#,
        r#"]}}"#,
    );
    let data = parse(state_text).unwrap();
    let rows = places_rows(&State::new(&data));
    let hidden: Vec<&Row> = rows
        .iter()
        .filter(|r| r.kind == Kind::HiddenDevice)
        .collect();
    assert_eq!(hidden.len(), 6);

    // Identical payload across partuuid: vs uuid: keeps namespace prefix and stays distinct.
    let c0 = say(&hidden[0].caption);
    let c1 = say(&hidden[1].caption);
    assert_eq!(c0, "partuuid:89abcdef");
    assert_eq!(c1, "uuid:89abcdef");
    assert_ne!(c0, c1);

    // Long same-prefix /dev/mapper/ basenames bound width <= 16 chars, use U+2026 (never "..."), and keep differing tails.
    let c2 = say(&hidden[2].caption);
    let c3 = say(&hidden[3].caption);
    assert!(c2.chars().count() <= 16, "c2 too wide: {c2}");
    assert!(c3.chars().count() <= 16, "c3 too wide: {c3}");
    assert!(
        c2.starts_with('\u{2026}') && c3.starts_with('\u{2026}'),
        "expected U+2026: {c2} vs {c3}"
    );
    assert!(
        !c2.contains("...") && !c3.contains("..."),
        "ASCII triple dots forbidden: {c2} vs {c3}"
    );
    assert!(c2.ends_with("01") && c3.ends_with("02"), "got {c2} vs {c3}");
    assert_ne!(c2, c3);

    // Same namespace + identical head8 and tail8 differing only in the middle still stay distinct, bounded, and use U+2026.
    let c4 = say(&hidden[4].caption);
    let c5 = say(&hidden[5].caption);
    assert!(c4.chars().count() <= 17, "c4 too wide: {c4}");
    assert!(c5.chars().count() <= 17, "c5 too wide: {c5}");
    assert!(
        !c4.contains("...") && !c5.contains("..."),
        "ASCII triple dots forbidden: {c4} vs {c5}"
    );
    assert_ne!(c4, c5);
}

#[test]
fn invisible_spacing_folds_duplicates_and_zwsp_only_label_falls_back_to_id() {
    let state_text = concat!(
        r#"{"places":{"hiddenDevices":["#,
        r#"{"id":"uuid:12345678","label":"Work SSD"},{"id":"uuid:87654321","label":"Work\u00a0SSD"},"#,
        r#"{"id":"uuid:11112222","label":"WorkSSD"},{"id":"uuid:33334444","label":"Work\u200bSSD"},"#,
        r#"{"id":"uuid:44445555","label":"WorkSSD\u00a0\u200b"},{"id":"uuid:66667777","label":"Work\u2063SSD"},"#,
        r#"{"id":"uuid:55556666","label":"\u200b"},{"id":"uuid:77778888","label":"\u00a0\u200b\ufeff"},"#,
        r#"{"id":"uuid:99990001","label":"\u2063"},{"id":"uuid:99990002","label":"\u200d"},"#,
        r#"{"id":"uuid:99990003","label":"\u200c"}"#,
        r#"]}}"#,
    );
    let data = parse(state_text).unwrap();
    let hidden: Vec<Row> = places_rows(&State::new(&data))
        .into_iter()
        .filter(|r| r.kind == Kind::HiddenDevice)
        .collect();
    assert_eq!(hidden.len(), 11);
    for (idx, lbl, cap) in [
        (0, "Work SSD", "12345678"),
        (1, "Work\u{00a0}SSD", "87654321"),
        (2, "WorkSSD", "11112222"),
        (3, "Work\u{200b}SSD", "33334444"),
        (4, "WorkSSD\u{00a0}\u{200b}", "44445555"),
        (5, "Work\u{2063}SSD", "66667777"),
    ] {
        assert_eq!(
            (say(&hidden[idx].label), say(&hidden[idx].caption)),
            (lbl.into(), cap.into())
        );
    }
    for (idx, id) in [
        (6, "uuid:55556666"),
        (7, "uuid:77778888"),
        (8, "uuid:99990001"),
        (9, "uuid:99990002"),
        (10, "uuid:99990003"),
    ] {
        assert_eq!(say(&hidden[idx].label), id);
    }
    assert_ne!(canonical_fold("a\u{200c}b"), canonical_fold("ab"));
    assert_ne!(canonical_fold("a\u{200d}b"), canonical_fold("ab"));
    assert_eq!(canonical_fold("WorkSSD\u{00a0}\u{200b}"), "workssd");
    assert_eq!(canonical_fold("Work\u{2063}SSD"), "workssd");
}
