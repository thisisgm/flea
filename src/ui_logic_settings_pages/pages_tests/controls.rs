use super::*;

#[test]
fn view_rows_read_every_stored_value() {
    let state = r#"{"view":"grid","density":"comfortable","columns":["name","kind"],
        "preview":{"column":false,"loadOn":"manual","thumbnails":"off","thumbSize":"xlarge","ctrlZoom":false}}"#;
    let rows = view(state);
    assert!(!rows.iter().any(|row| row.id == "view"));
    assert_eq!(say(&find(&rows, "columns").value), "Name, Kind");
    assert_eq!(
        say(&find(&view("{}"), "columns").value),
        "Name, Size, Modified"
    );
    assert_eq!(
        say(&find(&view(r#"{"columns":["name","owner"]}"#), "columns").value),
        "Name, Owner"
    );
    assert_eq!(find(&rows, "density").selected, "comfortable");
    assert_eq!(find(&view("{}"), "density").selected, "compact");
    assert_eq!(find(&rows, "foldersFirst").glyph, "folders-first");
    assert_eq!(SECTIONS[section_index("preview")].glyph, "preview");
    assert_eq!(
        say(&find(&rows, "groupByKind").caption),
        "folders, photos, files"
    );
    assert_eq!(
        labels(find(&rows, "wrapCursor")),
        ["Off", "Wrap at list ends", "Grid rows", "Both"]
    );
    let escape = find(&rows, "escapeUp");
    assert_eq!(
        format!(
            "{}|{}|{}",
            say(&escape.label),
            escape.on,
            say(&escape.caption)
        ),
        "Escape goes up a folder|false|with nothing to close"
    );
    assert!(find(&view(r#"{"escapeUp":true}"#), "escapeUp").on);
    let open = find(&rows, "openMode");
    assert_eq!(
        (open.selected.as_str(), open.values.join(",")),
        ("double", "double,single".into())
    );
    assert_eq!(labels(open), ["Double Click", "Single Click"]);
    assert_eq!(open.glyph, "pointer");
    assert_eq!(find(&rows, "escapeUp").glyph, "");
    assert_eq!(
        find(&view(r#"{"openMode":"single"}"#), "openMode").selected,
        "single"
    );
    assert!(!rows.iter().any(|row| row.id == "clickRename"));
    assert_eq!(
        format!(
            "{}|{}",
            say(&find(&rows, "highlightToday").label),
            find(&rows, "highlightToday").on
        ),
        "Highlight today's dates|false"
    );
    assert!(find(&view(r#"{"highlightToday":true}"#), "highlightToday").on);
    assert_eq!(find(&rows, "columnsLimit").selected, "3");
    assert_eq!(
        find(&view(r#"{"columnsLimit":4}"#), "columnsLimit").selected,
        "4"
    );
    assert!(rows.last().unwrap().footer);
}

#[test]
fn view_gains_git_status_before_today_and_off_as_it_ships() {
    let rows = view("{}");
    let git = rows.iter().position(|r| r.id == "showGitStatus").unwrap();
    assert_eq!(rows[git + 1].id, "highlightToday");
    assert_eq!(rows[git - 1].id, "columnsLimit");
    assert_eq!(
        format!(
            "{}|{}|{}",
            say(&rows[git].label),
            rows[git].glyph,
            rows[git].on
        ),
        "Show Git status|folder-git-2|false"
    );
    assert!(find(&view(r#"{"showGitStatus":true}"#), "showGitStatus").on);
    assert_eq!(
        labels(find(&rows, "sort.key")),
        ["Name", "Size", "Modified", "Created", "Kind"]
    );
}

#[test]
fn opening_rows_and_the_last_folder_hint() {
    let opening = view("{}");
    assert_eq!(find(&opening, "startIn").selected, "home");
    assert_eq!(find(&opening, "startIn").values, ["home", "last", "folder"]);
    assert_eq!(
        labels(find(&opening, "startIn")),
        ["Home", "Last", "Chosen"]
    );
    assert_eq!(say(&find(&opening, "startFolder").value), "Use this folder");
    assert_eq!(find(&opening, "newTab").selected, "current");
    assert_eq!(
        find(&opening, "newTab").values,
        ["current", "home", "start"]
    );
    let opened = view(r#"{"startIn":"folder","startFolder":"/home/gm/Work","newTab":"home"}"#);
    assert_eq!(say(&find(&opened, "startFolder").value), "/home/gm/Work");
    assert_eq!(find(&opened, "startIn").selected, "folder");
    assert_eq!(find(&opened, "newTab").selected, "home");
    let hint = "Last folder reopens every tab you had.";
    let hinted = view(r#"{"startIn":"last"}"#);
    let at: Vec<usize> = hinted
        .iter()
        .enumerate()
        .filter(|(_, r)| say(&r.label) == hint)
        .map(|(i, _)| i)
        .collect();
    assert_eq!(at.len(), 1);
    assert_eq!(hinted[at[0]].kind, Kind::Hint);
    assert_eq!(
        at[0] - hinted.iter().position(|r| r.id == "startIn").unwrap(),
        1
    );
    assert!(!view(r#"{"startIn":"folder"}"#)
        .iter()
        .any(|r| say(&r.label) == hint));
    assert!(!view("{}").iter().any(|r| say(&r.label) == hint));
}

#[test]
fn the_save_footer_is_muted_and_a_failure_keeps_its_error_role() {
    let saved = view("{}");
    let last = saved.last().unwrap();
    assert_eq!(
        format!("{}|{:?}|{}", say(&last.label), last.role, last.footer),
        "Saved|None|true"
    );
    let data = json("{}");
    let failed = view_rows(&State {
        save_error: Some(Text::Key("settings.error.save_session")),
        ..State::new(&data)
    });
    let last = failed.last().unwrap();
    assert_eq!(
        format!("{}|{:?}|{}", say(&last.label), last.role, last.footer),
        "Could not save settings \u{b7} changes apply to this session only|Error|true"
    );
}

#[test]
fn preview_rows_keep_their_dependents() {
    let state = r#"{"preview":{"column":false,"loadOn":"manual","thumbnails":"off","thumbSize":"xlarge","ctrlZoom":false}}"#;
    let data = json(state);
    let preview = preview_rows(&State::new(&data));
    assert!(!find(&preview, "preview.column").on);
    assert_eq!(say(&find(&preview, "preview.loadOn").value), "Manual");
    assert_eq!(
        find(&preview, "preview.thumbSize").values,
        ["small", "medium", "large", "xlarge", "huge", "largest"]
    );
    assert_eq!(find(&preview, "preview.thumbnails").selected, "off");
    assert_eq!(
        say(&find(&preview, "preview.externalThumbnails").value),
        "Local + USB"
    );
    let sizes = ["Small", "Medium", "Large", "Extra large", "Huge", "Largest"];
    for (value, word) in ["small", "medium", "large", "xlarge", "huge", "largest"]
        .iter()
        .zip(sizes)
    {
        let data = json(&format!(r#"{{"preview":{{"thumbSize":"{value}"}}}}"#));
        let row = find(&preview_rows(&State::new(&data)), "preview.thumbSize").clone();
        assert!(row.caption.is_empty());
        assert_eq!(say(&row.value), word);
    }
    let hint = &preview[5];
    assert_eq!(
        format!("{:?}|{}|{}", hint.kind, say(&hint.label), hint.footer),
        "Hint|Ctrl+Space loads the current selection.|false"
    );
    assert_eq!(
        say(&preview_rows(&State::new(&json("{}")))[5].label),
        "Automatic follows the cursor."
    );
    let shown_data = json(r#"{"preview":{"column":true,"thumbnails":"off"}}"#);
    let shown = preview_rows(&State::new(&shown_data));
    let load = find(&preview, "preview.loadOn");
    assert_eq!(
        (
            load.available,
            focusable(load),
            find(&shown, "preview.loadOn").available
        ),
        (false, false, true)
    );
    assert!(find(&shown, "preview.thumbSize").available);
    assert!(!find(&shown, "preview.externalThumbnails").available);
}

#[test]
fn columns_rows_lock_name_and_read_stored_columns() {
    let data = json(r#"{"columns":["name","kind"]}"#);
    let columns = column_rows(&data);
    assert_eq!(columns[1].kind, Kind::Lock);
    assert!(find(&columns, "column:kind").on);
    assert!(!find(&columns, "column:size").on);
}

#[test]
fn columns_rows_follow_the_stored_order_and_a_switch_never_moves_one() {
    let ids = |text: &str| -> Vec<String> {
        let rows = column_rows(&json(text));
        assert!(!column_grip(&rows[1]), "the name always leads");
        let grips = rows.into_iter().filter(column_grip);
        grips.map(|row| row.id.replace("column:", "")).collect()
    };
    let shipped = ["mode", "size", "date", "created", "kind"];
    assert_eq!(ids("{}"), shipped);
    assert_eq!(ids(r#"{"columns":["name","date","mode"]}"#), shipped);
    let moved = ["kind", "date", "size", "mode", "created"];
    for shown in [r#"["name"]"#, r#"["name","size","kind"]"#] {
        let text = format!(
            r#"{{"columns":{shown},"columnOrder":["kind","date","size","mode","created"]}}"#
        );
        assert_eq!(ids(&text), moved);
    }
    let hint = column_rows(&json("{}")).pop().unwrap();
    assert_eq!(hint.kind, Kind::Hint);
    assert_eq!(
        say(&hint.label),
        "Drag a grip or press Shift+K and Shift+J to reorder the columns."
    );
    // View's own Columns row names the shown ones as List draws them.
    let summary = |text: &str| say(&find(&view(text), "columns").value);
    assert_eq!(
        summary(r#"{"columns":["name","date","size"]}"#),
        "Name, Size, Modified"
    );
    assert_eq!(
        summary(r#"{"columns":["name","size","date"],"columnOrder":["date","size"]}"#),
        "Name, Modified, Size"
    );
}

#[test]
fn sections_carry_plugins_in_place_of_the_shelf() {
    let ids: Vec<&str> = SECTIONS.iter().map(|s| s.id).collect();
    assert_eq!(
        ids,
        ["view", "places", "plugins", "preview", "keys", "display", "menus", "about"]
    );
    assert_eq!(section_index("nothing"), 0);
    assert_eq!(say(&Text::Key(SECTIONS[2].label)), "Plugins");
    let data = json("{}");
    let plugins = vec![Row::group("settings.group.view")];
    assert_eq!(
        rows("plugins", &State::new(&data), plugins.clone(), Vec::new),
        plugins
    );
    assert_eq!(
        rows("unknown", &State::new(&data), Vec::new(), Vec::new),
        key_rows(&State::new(&data))
    );
}

// The schema keys View draws read their own stored values and fall back to the shipped defaults.
#[test]
fn view_controls_read_their_stored_keys_and_the_shipped_defaults() {
    let rows = view("{}");
    assert_eq!(find(&rows, "addressBar").selected, "breadcrumb");
    assert_eq!(say(&find(&rows, "addressBar").value), "Breadcrumb");
    assert!(!find(&rows, "openFoldersWhileDragging").on);
    assert_eq!(say(&find(&rows, "rememberPerFolder").value), "Sort");
    let rows =
        view(r#"{"addressBar":"path","openFoldersWhileDragging":true,"rememberSort":false}"#);
    assert_eq!(find(&rows, "addressBar").selected, "path");
    assert_eq!(say(&find(&rows, "addressBar").value), "Path");
    assert!(find(&rows, "openFoldersWhileDragging").on);
    assert_eq!(say(&find(&rows, "rememberPerFolder").value), "Off");
}

// tests/js/settings.js withoutKeys: a key the preset leaves unbound leaves its hint out, so no sentence is drawn with a hole.
#[test]
fn an_unbound_key_leaves_its_hint_out_and_no_sentence_is_holed() {
    let (empty, manual) = (json("{}"), json(r#"{"preview":{"loadOn":"manual"}}"#));
    let state = State::new(&empty);
    let holed = |text: &str| {
        text.trim().is_empty()
            || text.starts_with(' ')
            || text.contains("  ")
            || [" .", " ,", " ;"].iter().any(|gap| text.contains(gap))
    };
    for row in display_rows(&state)
        .iter()
        .chain(&preview_rows(&State::new(&manual)))
        .filter(|row| row.kind == Kind::Hint)
    {
        assert!(!holed(&say(&row.label)), "{:?}", say(&row.label));
    }
    let keys = |list: &[&str]| list.iter().map(|key| (*key).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        display::sentence(
            "settings.hint.text_keys",
            keys(&["ctrl-shift-+", "", "ctrl-shift-0"])
        ),
        None
    );
    assert_eq!(
        display::sentence("settings.hint.text_keys", keys(&["", "", ""])),
        None
    );
    let drawn = display::sentence("settings.hint.text_keys", keys(&["a", "b", "c"]))
        .map(|text| say(&text))
        .unwrap_or_default();
    assert!(
        drawn.contains("step through them") && !holed(&drawn),
        "{drawn:?}"
    );
    assert!(view::load_hint(true, String::new()).is_none());
    assert_eq!(
        view::load_hint(true, "ctrl-space".into())
            .map(|row| say(&row.label))
            .as_deref(),
        Some("ctrl-space loads the current selection.")
    );
    assert_eq!(
        view::load_hint(false, String::new())
            .map(|row| say(&row.label))
            .as_deref(),
        Some("Automatic follows the cursor.")
    );
    assert_eq!(
        say(&super::super::super::textsize::announce(
            super::super::super::textsize::Stored::Stop(16),
            14,
            ""
        )),
        "Text size 16 px"
    );
}

// tests/js/settings.js: every preset's section names its own preset in the choice.
#[test]
fn every_preset_section_names_its_own_preset() {
    let data = json("{}");
    let named: Vec<String> = PRESETS
        .iter()
        .map(|preset| {
            say(&key_rows(&State {
                preset,
                ..State::new(&data)
            })[1]
                .value)
        })
        .collect();
    assert_eq!(named, ["Default", "Vim", "Mac", "Windows", "Commander"]);
}
