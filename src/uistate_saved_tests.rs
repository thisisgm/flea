use super::*;

// ColumnsWidth caps the count at 5 and ListColumns040 remembers a dragged edge per column.
#[test]
fn a_column_limit_caps_and_a_width_remembers_only_its_own_rails() {
    let current = from_file("{}");
    for good in [
        r#"{"columnsLimit":2}"#,
        r#"{"columnsLimit":5}"#,
        r#"{"columnWidths":{}}"#,
        r#"{"columnWidths":{"size":120}}"#,
        r#"{"columnWidths":{"mode":48,"size":70,"date":480,"kind":130}}"#,
        r#"{"columnOrder":[]}"#,
        r#"{"columnOrder":["kind","date","size","mode"]}"#,
    ] {
        let p = jsondoc::parse(good).expect("patch parses");
        assert!(patched(&current, &p).is_ok(), "{} is a column value", good);
    }
    for (bad, named) in [
        (r#"{"columnsLimit":1}"#, "columnsLimit"),
        (r#"{"columnsLimit":6}"#, "columnsLimit"),
        (r#"{"columnsLimit":"5"}"#, "columnsLimit"),
        (r#"{"columnWidths":{"size":47}}"#, "columnWidths"),
        (r#"{"columnWidths":{"size":481}}"#, "columnWidths"),
        (r#"{"columnWidths":{"name":100}}"#, "columnWidths"),
        (r#"{"columnWidths":[]}"#, "columnWidths"),
        (r#"{"columnOrder":["name","size"]}"#, "columnOrder"),
        (r#"{"columnOrder":["size","size"]}"#, "columnOrder"),
        (r#"{"columnOrder":"size"}"#, "columnOrder"),
    ] {
        let p = jsondoc::parse(bad).expect("patch parses");
        let message = patched(&current, &p).expect_err("the patch must be refused");
        assert!(
            message.contains(named),
            "{} should name {}, got {}",
            bad,
            named,
            message
        );
    }
    // A hand-edited order heals: unknown and repeated keys drop, the rest keep their places.
    let read = from_file(r#"{"columnOrder":["kind","owner","kind","size"]}"#);
    assert_eq!(
        read.get("columnOrder"),
        Some(&jsondoc::parse(r#"["kind","size"]"#).expect("order parses"))
    );
    // A file carrying one costs that key its own default, and the key beside it still stands.
    let read =
        from_file(r#"{"columnsLimit":9,"columnWidths":{"size":10},"density":"comfortable"}"#);
    assert_eq!(read.get("columnsLimit").and_then(Json::as_f64), Some(3.0));
    assert_eq!(
        read.get("columnWidths")
            .and_then(Json::as_object)
            .map(<[(String, Json)]>::len),
        Some(0)
    );
    assert_eq!(
        read.get("density").and_then(Json::as_str),
        Some("comfortable")
    );
}

// hiddenCols named what was hidden; columns names what is shown, so the migration inverts it.
#[test]
fn the_view_json_migration_carries_hiddencols_across_and_drops_uiscale() {
    let migrated = from_view_json(r#"{"hiddenCols":["kind","mode"],"uiScale":1.4}"#);
    let cols: Vec<&str> = migrated
        .get("columns")
        .and_then(Json::as_array)
        .expect("columns")
        .iter()
        .filter_map(Json::as_str)
        .collect();
    assert_eq!(cols, ["name", "size", "date"]);
    assert!(
        migrated.get("uiScale").is_none(),
        "uiScale is dropped, not carried"
    );
    assert!(text(&from_view_json(r#"{"hiddenCols":[]}"#)).contains("\"kind\""));
    let nothing_hidden = from_view_json(r#"{"hiddenCols":[]}"#);
    let all: Vec<&str> = nothing_hidden
        .get("columns")
        .and_then(Json::as_array)
        .expect("columns")
        .iter()
        .filter_map(Json::as_str)
        .collect();
    assert_eq!(all, ["name", "mode", "size", "date", "kind"]);
    assert_eq!(text(&from_view_json("{oops")), text(&defaults()));
}

// Settings > View > Opening accepts a place or empty string, never a relative path.
#[test]
fn an_opening_folder_is_a_place_or_nothing() {
    let kept = from_file(r#"{"startIn":"folder","startFolder":"/home/gm/Work","newTab":"home"}"#);
    assert_eq!(kept.get("startIn").and_then(Json::as_str), Some("folder"));
    assert_eq!(
        kept.get("startFolder").and_then(Json::as_str),
        Some("/home/gm/Work")
    );
    assert_eq!(kept.get("newTab").and_then(Json::as_str), Some("home"));
    let uri = from_file(r#"{"lastPath":"smb://example.com/isos"}"#);
    assert_eq!(
        uri.get("lastPath").and_then(Json::as_str),
        Some("smb://example.com/isos")
    );
    let empty = from_file(r#"{"startFolder":""}"#);
    assert_eq!(empty.get("startFolder").and_then(Json::as_str), Some(""));
    for bad in [
        r#"{"startFolder":"Work"}"#,
        r#"{"startFolder":"../Work"}"#,
        r#"{"startFolder":7}"#,
        r#"{"startFolder":null}"#,
        r#"{"startFolder":["/home/gm"]}"#,
    ] {
        let refused = from_file(bad);
        assert_eq!(
            refused.get("startFolder").and_then(Json::as_str),
            Some(""),
            "refused: {bad}"
        );
    }
    let mode = from_file(r#"{"startIn":"fromANewerFlea","newTab":"elsewhere"}"#);
    assert_eq!(mode.get("startIn").and_then(Json::as_str), Some("home"));
    assert_eq!(mode.get("newTab").and_then(Json::as_str), Some("current"));
}

// A width that is not a whole pixel is refused, the comment above is_column_widths.
#[test]
fn a_fractional_column_width_is_refused_while_whole_ones_land() {
    let current = from_file("{}");
    let half = jsondoc::parse(r#"{"columnWidths":{"size":120.5}}"#).expect("patch parses");
    let message = patched(&current, &half).expect_err("120.5 px is not a whole pixel");
    assert!(message.contains("columnWidths"), "got {}", message);
    let whole =
        jsondoc::parse(r#"{"columnWidths":{"size":120,"date":140}}"#).expect("patch parses");
    assert!(patched(&current, &whole).is_ok(), "whole pixels still land");
    let read = from_file(r#"{"columnWidths":{"size":120.5},"density":"comfortable"}"#);
    assert_eq!(
        read.get("columnWidths")
            .and_then(Json::as_object)
            .map(<[(String, Json)]>::len),
        Some(0)
    );
    assert_eq!(
        read.get("density").and_then(Json::as_str),
        Some("comfortable")
    );
}

// One bad folderSorts entry drops only itself on read; a patch naming one is still refused whole.
#[test]
fn a_bad_folder_sort_entry_costs_itself_and_not_the_map() {
    let read = from_file(
        r#"{"folderSorts":{"/home/gm/Work":{"key":"size","reverse":true},"Work":{"key":"size","reverse":true},"/home/gm/Photos":{"key":"date","reverse":false}}}"#,
    );
    let map = read
        .get("folderSorts")
        .and_then(Json::as_object)
        .expect("folderSorts");
    assert_eq!(
        map.len(),
        2,
        "only the relative path goes: {:?}",
        map.iter().map(|(k, _)| k).collect::<Vec<_>>()
    );
    assert!(map.iter().any(|(k, _)| k == "/home/gm/Work"));
    assert!(map.iter().any(|(k, _)| k == "/home/gm/Photos"));
    let current = from_file("{}");
    let bad = jsondoc::parse(r#"{"folderSorts":{"/a":{"key":"mode","reverse":false}}}"#)
        .expect("patch parses");
    let message = patched(&current, &bad).expect_err("a patch from Flea must be whole");
    assert!(message.contains("folderSorts"), "got {}", message);
}

#[test]
fn folder_view_patches_merge_per_folder_and_can_forget_one() {
    let current = from_file("{}");
    let a = jsondoc::parse(r#"{"folderViews":{"/a":"grid"}}"#).expect("patch parses");
    let b = jsondoc::parse(r#"{"folderViews":{"/b":"columns"}}"#).expect("patch parses");
    let both = patched(&patched(&current, &a).expect("a lands"), &b).expect("b lands");
    let map = both
        .get("folderViews")
        .and_then(Json::as_object)
        .expect("folderViews");
    assert_eq!(map.len(), 2);
    let forget = jsondoc::parse(r#"{"folderViews":{"/a":null}}"#).expect("patch parses");
    let kept = patched(&both, &forget).expect("forget lands");
    let map = kept
        .get("folderViews")
        .and_then(Json::as_object)
        .expect("folderViews");
    assert_eq!(map.len(), 1);
    assert_eq!(
        map.iter()
            .next()
            .map(|(key, value)| (key.as_str(), value.as_str())),
        Some(("/b", Some("columns")))
    );
}

// A relaunch reads what the last write rendered: the switch and each folder's view come back in order, and a re-view is newest.
#[test]
fn folder_views_survive_a_write_and_a_read_and_a_bad_entry_costs_only_itself() {
    let current = from_file("{}");
    assert_eq!(
        current.get("rememberViewPerFolder").and_then(Json::as_bool),
        Some(false),
        "off until the operator opts in"
    );
    let first =
        jsondoc::parse(r#"{"rememberViewPerFolder":true,"folderViews":{"/a":"grid","/b":"list"}}"#)
            .expect("patch parses");
    let again = jsondoc::parse(r#"{"folderViews":{"/a":"columns"}}"#).expect("patch parses");
    let written =
        patched(&patched(&current, &first).expect("first lands"), &again).expect("again lands");
    let relaunched = from_file(&jsondoc::render(&written));
    assert_eq!(
        relaunched
            .get("rememberViewPerFolder")
            .and_then(Json::as_bool),
        Some(true)
    );
    let views = |doc: &Json| {
        doc.get("folderViews")
            .and_then(Json::as_object)
            .expect("folderViews")
            .iter()
            .map(|(path, view)| format!("{}={}", path, view.as_str().unwrap_or("")))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        views(&relaunched),
        ["/b=list", "/a=columns"],
        "both survive, the re-view newest"
    );
    let edited = from_file(
        r#"{"rememberViewPerFolder":"yes","folderViews":{"/a":"grid","/b":"dual","c":"list","/d":7,"/e":"columns"}}"#,
    );
    assert_eq!(
        views(&edited),
        ["/a=grid", "/e=columns"],
        "the dual layout, a relative path and a non-string go and the rest stay"
    );
    assert_eq!(
        edited.get("rememberViewPerFolder").and_then(Json::as_bool),
        Some(false),
        "a switch that is no boolean reads as off"
    );
}

// G1: two remembered folders both survive, a null forgets, a re-sort is newest; widths per key.
#[test]
fn map_patches_merge_per_entry_and_a_null_forgets() {
    let current = from_file("{}");
    let a = jsondoc::parse(r#"{"folderSorts":{"/a":{"key":"size","reverse":true}}}"#)
        .expect("patch parses");
    let after_a = patched(&current, &a).expect("the first folder lands");
    let b = jsondoc::parse(r#"{"folderSorts":{"/b":{"key":"name","reverse":false}}}"#)
        .expect("patch parses");
    let both = patched(&after_a, &b).expect("the second folder lands");
    let map = both
        .get("folderSorts")
        .and_then(Json::as_object)
        .expect("folderSorts");
    assert!(map.iter().any(|(k, _)| k == "/a"), "/a survives /b landing");
    assert!(map.iter().any(|(k, _)| k == "/b"), "/b landed");
    let gone = jsondoc::parse(r#"{"folderSorts":{"/a":null}}"#).expect("patch parses");
    let kept = patched(&both, &gone).expect("a null forget lands");
    let map = kept
        .get("folderSorts")
        .and_then(Json::as_object)
        .expect("folderSorts");
    assert!(!map.iter().any(|(k, _)| k == "/a"), "/a is forgotten");
    assert!(map.iter().any(|(k, _)| k == "/b"), "/b survives the forget");
    let again = jsondoc::parse(r#"{"folderSorts":{"/a":{"key":"date","reverse":false}}}"#)
        .expect("patch parses");
    let two = patched(&kept, &again).expect("/a returns");
    let resort = jsondoc::parse(r#"{"folderSorts":{"/b":{"key":"name","reverse":false}}}"#)
        .expect("patch parses");
    let moved = patched(&two, &resort).expect("re-sort lands");
    let keys: Vec<&str> = moved
        .get("folderSorts")
        .and_then(Json::as_object)
        .expect("folderSorts")
        .iter()
        .map(|(k, _)| k.as_str())
        .collect();
    assert_eq!(keys, ["/a", "/b"], "a re-sort is the newest");
    let w = jsondoc::parse(r#"{"columnWidths":{"size":120}}"#).expect("patch parses");
    let after_w = patched(&current, &w).expect("the first width lands");
    let v = jsondoc::parse(r#"{"columnWidths":{"date":140}}"#).expect("patch parses");
    let widths = patched(&after_w, &v).expect("the second width lands");
    let map = widths
        .get("columnWidths")
        .and_then(Json::as_object)
        .expect("columnWidths");
    assert_eq!(map.len(), 2, "both widths survive");
    assert!(
        map.iter().any(|(k, _)| k == "size"),
        "size survives date landing"
    );
}

fn volume_of(doc: &Json) -> Option<f64> {
    doc.get("preview")
        .and_then(|p| p.get("volume"))
        .and_then(Json::as_f64)
}

// preview.volume is the media level, 0 to 100, and 100 is the full-scale output a file without the key plays at.
#[test]
fn a_preview_volume_survives_a_write_and_a_file_without_one_reads_full_scale() {
    assert_eq!(volume_of(&from_file("{}")), Some(100.0));
    for level in ["0", "37", "100"] {
        let patch = jsondoc::parse(&format!(r#"{{"preview":{{"volume":{}}}}}"#, level))
            .expect("patch parses");
        let written = patched(&from_file("{}"), &patch).expect("a whole level lands");
        let expected = level.parse::<f64>().ok();
        assert_eq!(
            volume_of(&written),
            expected,
            "the patched document holds {}",
            level
        );
        assert_eq!(
            volume_of(&from_file(&text(&written))),
            expected,
            "{} reads back after the file is written",
            level
        );
    }
}

#[test]
fn a_preview_volume_that_is_not_a_whole_level_reads_full_scale_and_a_patch_for_it_is_refused() {
    for bad in ["101", "-1", "37.5", r#""loud""#] {
        let stored = format!(r#"{{"preview":{{"volume":{},"thumbSize":"large"}}}}"#, bad);
        let read = from_file(&stored);
        assert_eq!(
            volume_of(&read),
            Some(100.0),
            "{} falls back to full scale",
            bad
        );
        assert_eq!(
            read.get("preview")
                .and_then(|p| p.get("thumbSize"))
                .and_then(Json::as_str),
            Some("large")
        );
        let patch = jsondoc::parse(&format!(r#"{{"preview":{{"volume":{}}}}}"#, bad))
            .expect("patch parses");
        let message =
            patched(&from_file("{}"), &patch).expect_err("a patch from Flea must be whole");
        assert!(message.contains("volume"), "got {}", message);
    }
}
