use super::*;
use crate::jsondoc;

fn text(v: &Json) -> String {
    jsondoc::render(v)
}

#[test]
fn favourite_records_survive_and_width_snaps_independently() {
    let text = r#"{"places":{"favourites":[{"label":"","path":"relative"},17,"legacy",{"label":"A","path":"/a"},{"label":"A","path":"/a"}],"sidebarWidth":999}}"#;
    let original = jsondoc::parse(text).unwrap();
    let state = from_file(text);
    assert_eq!(
        state.get("places").unwrap().get("favourites"),
        original.get("places").unwrap().get("favourites")
    );
    assert_eq!(
        state
            .get("places")
            .unwrap()
            .get("sidebarWidth")
            .unwrap()
            .as_f64(),
        Some(256.0)
    );
    let invalid = from_file(r#"{"places":{"sidebarWidth":"wide"}}"#);
    assert_eq!(
        invalid
            .get("places")
            .unwrap()
            .get("sidebarWidth")
            .unwrap()
            .as_f64(),
        Some(192.0)
    );
}

#[test]
fn a_malformed_file_returns_the_full_default_shape_rather_than_throwing() {
    for bad in ["{oops", "", "[]", "\"a string\"", "{\"view\": }"] {
        assert_eq!(
            text(&from_file(bad)),
            text(&defaults()),
            "{} should read as the defaults",
            bad
        );
    }
}

#[test]
fn an_unknown_value_costs_exactly_one_key_and_leaves_every_other_alone() {
    let merged = from_file(r#"{"view":"miller","density":"comfortable","hidden":true}"#);
    assert_eq!(merged.get("view").and_then(Json::as_str), Some("list"));
    assert_eq!(
        merged.get("density").and_then(Json::as_str),
        Some("comfortable")
    );
    assert_eq!(merged.get("hidden").and_then(Json::as_bool), Some(true));
    // The picker's own view answers the same way: a word it cannot draw costs the default.
    let remembered = from_file(r#"{"pickerView":"columns"}"#);
    assert_eq!(
        remembered.get("pickerView").and_then(Json::as_str),
        Some("list")
    );
    let kept = from_file(r#"{"pickerView":"grid"}"#);
    assert_eq!(kept.get("pickerView").and_then(Json::as_str), Some("grid"));
}

// SettingsKeys.html: a missing or unrecognised preset falls back to Default, discarding nothing.
#[test]
fn a_stored_preset_this_build_cannot_honour_reads_back_as_default() {
    assert_eq!(
        from_file("{}").get("keys").and_then(Json::as_str),
        Some("default")
    );
    for stored in ["default", "vim", "mac", "windows"] {
        let kept = from_file(&format!(r#"{{"keys":"{}"}}"#, stored));
        assert_eq!(
            kept.get("keys").and_then(Json::as_str),
            Some(stored),
            "{} is a shipped preset",
            stored
        );
    }
    let merged = from_file(r#"{"keys":"emacs","hidden":true}"#);
    assert_eq!(merged.get("keys").and_then(Json::as_str), Some("default"));
    assert_eq!(
        merged.get("hidden").and_then(Json::as_bool),
        Some(true),
        "the bad name costs only its own key"
    );
}

#[test]
fn a_bad_nested_value_costs_its_own_leaf_and_not_its_siblings() {
    let merged = from_file(r#"{"places":{"showHome":"yes","showTrash":false,"sidebarWidth":0}}"#);
    let places = merged.get("places").expect("places");
    assert_eq!(places.get("showHome").and_then(Json::as_bool), Some(true));
    assert_eq!(places.get("showTrash").and_then(Json::as_bool), Some(false));
    assert_eq!(
        places.get("sidebarWidth").and_then(Json::as_f64),
        Some(160.0)
    );
}

#[test]
fn an_unknown_key_is_kept_and_rewritten_untouched_at_both_levels() {
    let merged = from_file(r#"{"fromANewerFlea":{"a":[1,"two"]},"places":{"newLeaf":7}}"#);
    assert_eq!(
        text(merged.get("fromANewerFlea").expect("top-level unknown")),
        "{\n  \"a\": [\n    1,\n    \"two\"\n  ]\n}\n"
    );
    assert_eq!(
        merged
            .get("places")
            .and_then(|p| p.get("newLeaf"))
            .and_then(Json::as_f64),
        Some(7.0)
    );
}

// Retired view keys load as unknown leaves, but cannot be patched into state.
#[test]
fn retired_document_views_load_but_patches_are_refused() {
    let merged = from_file(
        r#"{"preview":{"markdownView":"source","htmlView":"source","thumbSize":"large"},"view":"columns"}"#,
    );
    assert_eq!(merged.get("view").and_then(Json::as_str), Some("columns"));
    let preview = merged.get("preview").expect("preview");
    assert_eq!(
        preview.get("thumbSize").and_then(Json::as_str),
        Some("large")
    );
    assert_eq!(
        preview.get("markdownView").and_then(Json::as_str),
        Some("source")
    );
    assert_eq!(
        preview.get("htmlView").and_then(Json::as_str),
        Some("source")
    );
    let next = patched(&merged, &jsondoc::parse(r#"{"density":"tight"}"#).unwrap())
        .expect("unrelated patch applies");
    let loaded = from_file(&text(&next));
    for leaf in ["markdownView", "htmlView"] {
        assert!(
            from_file("{}").get("preview").unwrap().get(leaf).is_none(),
            "fresh state has no {leaf}"
        );
        assert_eq!(
            loaded
                .get("preview")
                .unwrap()
                .get(leaf)
                .and_then(Json::as_str),
            Some("source")
        );
        for value in ["source", "rendered", "unknown"] {
            let patch =
                jsondoc::parse(&format!(r#"{{"preview":{{"{leaf}":"{value}"}}}}"#)).unwrap();
            assert!(patched(&from_file("{}"), &patch)
                .unwrap_err()
                .contains(leaf));
            assert!(patched(&loaded, &patch).unwrap_err().contains(leaf));
        }
    }
    let unknown = jsondoc::parse(r#"{"preview":{"futureDocumentView":"source"}}"#).unwrap();
    assert!(patched(&merged, &unknown)
        .unwrap_err()
        .contains("futureDocumentView"));
}

#[test]
fn a_patch_merges_one_nested_leaf_without_clobbering_its_siblings() {
    // Onto a half a document, so the merge cannot be relying on the caller having a full one.
    let half = jsondoc::parse(r#"{"view":"grid"}"#).expect("half");
    let filled = patched(
        &half,
        &jsondoc::parse(r#"{"places":{"showHome":false}}"#).expect("patch"),
    )
    .expect("patch applies");
    assert_eq!(
        filled
            .get("places")
            .and_then(|p| p.get("showTrash"))
            .and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        filled
            .get("places")
            .and_then(|p| p.get("showHome"))
            .and_then(Json::as_bool),
        Some(false)
    );
    assert_eq!(filled.get("view").and_then(Json::as_str), Some("grid"));

    let current = from_file("{}");
    let patch = jsondoc::parse(r#"{"sort":{"reverse":true}}"#).expect("patch");
    let next = patched(&current, &patch).expect("patch applies");
    assert_eq!(
        next.get("sort")
            .and_then(|s| s.get("reverse"))
            .and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        next.get("sort")
            .and_then(|s| s.get("key"))
            .and_then(Json::as_str),
        Some("name")
    );
}

// The TUI submits view, hidden and sort; scale, menus and places are the GUI's and it leaves them alone.
#[test]
fn a_tui_patch_and_a_gui_patch_do_not_clobber_each_others_keys() {
    let gui = jsondoc::parse(r#"{"places":{"sidebarWidth":240},"menu":{"hidden":["paste"]}}"#)
        .expect("gui");
    let tui =
        jsondoc::parse(r#"{"view":"columns","hidden":true,"sort":{"key":"size"}}"#).expect("tui");
    let after_gui = patched(&from_file("{}"), &gui).expect("gui patch");
    let after_both = patched(&after_gui, &tui).expect("tui patch");
    assert_eq!(
        after_both
            .get("places")
            .and_then(|p| p.get("sidebarWidth"))
            .and_then(Json::as_f64),
        Some(224.0)
    );
    let hidden = after_both
        .get("menu")
        .and_then(|m| m.get("hidden"))
        .and_then(Json::as_array)
        .expect("menu.hidden");
    assert_eq!(
        hidden
            .iter()
            .filter_map(Json::as_str)
            .collect::<Vec<&str>>(),
        ["paste"]
    );
    assert_eq!(
        after_both.get("view").and_then(Json::as_str),
        Some("columns")
    );
    assert_eq!(after_both.get("hidden").and_then(Json::as_bool), Some(true));
    assert_eq!(
        after_both
            .get("sort")
            .and_then(|s| s.get("key"))
            .and_then(Json::as_str),
        Some("size")
    );
    let again = patched(&after_both, &gui).expect("gui patch again");
    assert_eq!(again.get("view").and_then(Json::as_str), Some("columns"));
    assert_eq!(
        again
            .get("sort")
            .and_then(|s| s.get("key"))
            .and_then(Json::as_str),
        Some("size")
    );
}

#[test]
fn a_patch_is_refused_whole_when_a_value_or_a_key_is_not_one_this_flea_knows() {
    let current = from_file("{}");
    for (patch, named) in [
        (r#"{"view":"miller"}"#, "view"),
        (
            r#"{"places":{"sidebarWidth":"wide"}}"#,
            "places.sidebarWidth",
        ),
        (r#"{"notAKey":1}"#, "notAKey"),
        (r#"{"menu":{"nope":1}}"#, "menu.nope"),
    ] {
        let p = jsondoc::parse(patch).expect("patch parses");
        let message = patched(&current, &p).expect_err("the patch must be refused");
        assert!(
            message.contains(named),
            "{} should name {}, got {}",
            patch,
            named,
            message
        );
    }
    assert!(patched(&current, &Json::Str("nope".to_string())).is_err());
}

#[test]
fn issue_535_created_column_and_sort_are_valid_and_ship_off_by_default() {
    let base = from_file("{}");
    let cols: Vec<&str> = base
        .get("columns")
        .and_then(Json::as_array)
        .unwrap()
        .iter()
        .filter_map(Json::as_str)
        .collect();
    assert!(!cols.contains(&"created"));
    for patch in [
        r#"{"columns":["name","size","date","created"]}"#,
        r#"{"columnWidths":{"created":140}}"#,
        r#"{"sort":{"key":"created","reverse":true}}"#,
        r#"{"folderSorts":{"/home/ed/Sync":{"key":"created","reverse":true}}}"#,
    ] {
        let p = jsondoc::parse(patch).expect("patch parses");
        assert!(patched(&base, &p).is_ok(), "{patch} must be accepted");
    }
}

#[path = "uistate_layout_tests.rs"]
mod layout;
#[path = "uistate_saved_tests.rs"]
mod saved;
