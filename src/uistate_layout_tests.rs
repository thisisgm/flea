use super::*;

// Handoff section 5a: "dual": { "paths": [left, right], "focus": 0 }, and an empty array means
// no dual-pane locations have been remembered. Three paths is a shape the restore cannot read.
#[test]
fn dual_paths_is_two_places_or_none_and_never_a_relative_name() {
    let enabled =
        jsondoc::parse(r#"{"view":"dual","dual":{"paths":["/tmp/left","/tmp/right"],"focus":1}}"#)
            .expect("dual patch");
    let restored = patched(&from_file("{}"), &enabled).expect("dual view is implemented");
    assert_eq!(restored.get("view").and_then(Json::as_str), Some("dual"));
    let current = from_file("{}");
    for good in [
        r#"{"dual":{"paths":[]}}"#,
        r#"{"dual":{"paths":["/home/gm","/tmp"]}}"#,
        r#"{"dual":{"paths":["smb://nas/share","/run/user/1000/gvfs/x"]}}"#,
    ] {
        let p = jsondoc::parse(good).expect("patch parses");
        assert!(
            patched(&current, &p).is_ok(),
            "{} is the shape 5a specifies",
            good
        );
    }
    for bad in [
        r#"{"dual":{"paths":["..","x","y"]}}"#,
        r#"{"dual":{"paths":["/home/gm"]}}"#,
        r#"{"dual":{"paths":["..","x"]}}"#,
        r#"{"dual":{"paths":["/home/gm",""]}}"#,
    ] {
        let p = jsondoc::parse(bad).expect("patch parses");
        let message = patched(&current, &p).expect_err("the patch must be refused");
        assert!(
            message.contains("dual.paths"),
            "{} should name dual.paths, got {}",
            bad,
            message
        );
    }
    // A file carrying the wrong shape costs that key alone and the pair beside it still stands.
    let read = from_file(r#"{"dual":{"paths":["..","x","y"],"focus":1}}"#);
    assert_eq!(
        read.get("dual")
            .and_then(|d| d.get("paths"))
            .and_then(Json::as_array)
            .map(<[Json]>::len),
        Some(0)
    );
    assert_eq!(
        read.get("dual")
            .and_then(|d| d.get("focus"))
            .and_then(Json::as_f64),
        Some(1.0)
    );
    // places.favourites keeps the loose rule, because handoff section 4 says a gvfs URI is one.
    let fav =
        jsondoc::parse(r#"{"places":{"favourites":["/a","/b","/c"]}}"#).expect("patch parses");
    assert!(
        patched(&current, &fav).is_ok(),
        "a favourites list is any length"
    );
}

// The Dual divider's remembered share is a whole number of ten-thousandths, 0 to 10000, and 5000 is the equal split.
#[test]
fn dual_split_is_a_whole_share_and_a_bad_one_costs_that_leaf_alone() {
    let current = from_file("{}");
    for good in ["0", "5000", "10000"] {
        let p =
            jsondoc::parse(&format!(r#"{{"dual":{{"split":{}}}}}"#, good)).expect("patch parses");
        let stored = patched(&current, &p).expect("a share in range is stored");
        assert_eq!(
            stored
                .get("dual")
                .and_then(|d| d.get("split"))
                .and_then(Json::as_f64),
            Some(good.parse::<f64>().unwrap())
        );
    }
    for bad in ["5000.5", "-1", "10001", r#""x""#] {
        let p =
            jsondoc::parse(&format!(r#"{{"dual":{{"split":{}}}}}"#, bad)).expect("patch parses");
        let message = patched(&current, &p).expect_err("the patch must be refused");
        assert!(
            message.contains("dual.split"),
            "{} should name dual.split, got {}",
            bad,
            message
        );
        let read = from_file(&format!(
            r#"{{"dual":{{"paths":["/tmp/left","/tmp/right"],"focus":1,"split":{}}}}}"#,
            bad
        ));
        let dual = read.get("dual").expect("dual group");
        assert_eq!(
            dual.get("split").and_then(Json::as_f64),
            Some(5000.0),
            "{} reads back as the equal split",
            bad
        );
        assert_eq!(dual.get("focus").and_then(Json::as_f64), Some(1.0));
        assert_eq!(
            dual.get("paths")
                .and_then(Json::as_array)
                .map(<[Json]>::len),
            Some(2)
        );
    }
    // The pane's own save is a {focus, paths} patch, and it must leave a stored share alone.
    let held = from_file(r#"{"dual":{"split":6500}}"#);
    let patch = jsondoc::parse(r#"{"dual":{"focus":1,"paths":["/tmp/left","/tmp/right"]}}"#)
        .expect("patch parses");
    let saved = patched(&held, &patch).expect("the pane's save is accepted");
    assert_eq!(
        saved
            .get("dual")
            .and_then(|d| d.get("split"))
            .and_then(Json::as_f64),
        Some(6500.0)
    );
    assert_eq!(
        saved
            .get("dual")
            .and_then(|d| d.get("focus"))
            .and_then(Json::as_f64),
        Some(1.0)
    );
}

// keys.toml holds 48 unique action ids and 32 of them are camelCase, so a hideable row named
// like one of those has to survive a read rather than take the whole array down with it.
#[test]
fn a_camel_case_action_id_is_a_menu_row_this_flea_can_keep_hidden() {
    let merged = from_file(r#"{"menu":{"hidden":["delete","newFolder","copy-path","copy_path"]}}"#);
    let hidden: Vec<&str> = merged
        .get("menu")
        .and_then(|m| m.get("hidden"))
        .and_then(Json::as_array)
        .expect("menu.hidden")
        .iter()
        .filter_map(Json::as_str)
        .collect();
    assert_eq!(
        hidden,
        [
            "delete",
            "newFolder",
            "copy-path",
            "copy_path",
            "pasteAs",
            "invertSelection",
            "run",
            "openAsText",
            "openAgent"
        ],
        "the ids survive the read, and the migration appends what the file never named"
    );
    // Still bounded: anything that is not an id costs the key its own default, as it always did.
    let shipped = crate::uischema::defaults();
    let shipped = shipped
        .get("menu")
        .and_then(|m| m.get("hidden"))
        .and_then(Json::as_array)
        .expect("shipped menu.hidden")
        .len();
    for bad in [
        r#"{"menu":{"hidden":["delete","rm -rf /"]}}"#,
        r#"{"menu":{"hidden":["delete",""]}}"#,
        r#"{"menu":{"hidden":["delete","a/b"]}}"#,
        r#"{"menu":{"hidden":["delete",1]}}"#,
    ] {
        let read = from_file(bad);
        let fell_back = read
            .get("menu")
            .and_then(|m| m.get("hidden"))
            .and_then(Json::as_array)
            .expect("menu.hidden");
        assert_eq!(
            fell_back.len(),
            shipped,
            "{} must cost the key its own default",
            bad
        );
    }
}

// Measured through the real singleton: seeded ["name","size","size","date"], one header-menu
// "Hide Size" click left the drawn set at name,size,date, so a duplicate costs the user a click.
#[test]
fn a_columns_array_holds_each_key_once_and_always_name() {
    let current = from_file("{}");
    for good in [
        r#"{"columns":["name"]}"#,
        r#"{"columns":["name","size","date"]}"#,
        r#"{"columns":["kind","name","mode","size","date"]}"#,
    ] {
        let p = jsondoc::parse(good).expect("patch parses");
        assert!(patched(&current, &p).is_ok(), "{} is a column set", good);
    }
    for bad in [
        r#"{"columns":[]}"#,
        r#"{"columns":["size","date"]}"#,
        r#"{"columns":["name","name"]}"#,
        r#"{"columns":["name","size","size"]}"#,
        r#"{"columns":["name","owner"]}"#,
        r#"{"columns":"name"}"#,
        r#"{"columns":["name",1]}"#,
    ] {
        let p = jsondoc::parse(bad).expect("patch parses");
        let message = patched(&current, &p).expect_err("the patch must be refused");
        assert!(
            message.contains("columns"),
            "{} should name columns, got {}",
            bad,
            message
        );
    }
    // A file carrying one costs that key its own default, and the key beside it still stands.
    let read = from_file(r#"{"columns":["size","size"],"density":"comfortable"}"#);
    let cols: Vec<&str> = read
        .get("columns")
        .and_then(Json::as_array)
        .expect("columns")
        .iter()
        .filter_map(Json::as_str)
        .collect();
    assert_eq!(cols, ["name", "size", "date"]);
    assert_eq!(
        read.get("density").and_then(Json::as_str),
        Some("comfortable")
    );
}

fn width_of(doc: &Json) -> Option<f64> {
    doc.get("preview")
        .and_then(|p| p.get("width"))
        .and_then(Json::as_f64)
}

// preview.width is the last Columns column's whole percent of the area, and 0 is the default third a file without the key draws.
#[test]
fn a_preview_width_survives_a_write_and_a_file_without_one_reads_the_default_third() {
    assert_eq!(width_of(&from_file("{}")), Some(0.0));
    for percent in ["0", "37", "100"] {
        let patch = jsondoc::parse(&format!(r#"{{"preview":{{"width":{}}}}}"#, percent))
            .expect("patch parses");
        let written = patched(&from_file("{}"), &patch).expect("a whole percent lands");
        let expected = percent.parse::<f64>().ok();
        assert_eq!(
            width_of(&written),
            expected,
            "the patched document holds {}",
            percent
        );
        assert_eq!(
            width_of(&from_file(&text(&written))),
            expected,
            "{} reads back after the file is written",
            percent
        );
    }
}

#[test]
fn a_preview_width_that_is_not_a_whole_percent_reads_the_default_third_and_a_patch_for_it_is_refused(
) {
    for bad in ["101", "-1", "37.5", r#""wide""#] {
        let stored = format!(r#"{{"preview":{{"width":{},"thumbSize":"large"}}}}"#, bad);
        let read = from_file(&stored);
        assert_eq!(
            width_of(&read),
            Some(0.0),
            "{} falls back to the default third",
            bad
        );
        assert_eq!(
            read.get("preview")
                .and_then(|p| p.get("thumbSize"))
                .and_then(Json::as_str),
            Some("large")
        );
        let patch =
            jsondoc::parse(&format!(r#"{{"preview":{{"width":{}}}}}"#, bad)).expect("patch parses");
        let message =
            patched(&from_file("{}"), &patch).expect_err("a patch from Flea must be whole");
        assert!(message.contains("width"), "got {}", message);
    }
}
