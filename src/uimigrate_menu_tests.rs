use super::*;
use crate::uischema::MENU_VERSION;

// A 0.3.7 file that showed Run Script never hid Actions, so the migration leaves its row shown.
#[test]
fn a_0_3_7_file_that_showed_run_script_keeps_actions_shown() {
    let read = from_file(r#"{"stateVersion":1,"menu":{"hidden":["delete","moveto","copyAs"]}}"#);
    let got = hidden(&read);
    assert!(
        got.iter().any(|id| id == "openAgent"),
        "the agent row still joins the hidden list"
    );
    assert!(
        !got.iter().any(|id| id == "actions"),
        "Run Script was shown, so Actions stays shown: {}",
        got.join(",")
    );
    assert_eq!(stamp(&read), Some(LATEST));
}

// Two windows and the TUI write under one lock: whoever migrates first, the stamp rides every later write.
#[test]
fn concurrent_writers_onto_an_old_file_migrate_it_once() {
    let d = TestDir::new("uimigrate-race");
    let s = store_with(&d, OLD);
    let patches = [
        r#"{"hidden":true}"#,
        r#"{"places":{"showUnmounted":false}}"#,
        r#"{"sort":{"key":"size"}}"#,
        r#"{"keys":"mac"}"#,
        r#"{"places":{"sidebarWidth":224}}"#,
        r#"{"view":"columns"}"#,
    ];
    std::thread::scope(|scope| {
        for text in patches {
            let s = &s;
            scope.spawn(move || s.update(&patch(text)).expect("concurrent write"));
        }
    });
    let stored = on_disk(&d);
    assert_eq!(
        (shown(&stored), stamp(&stored)),
        (Some(false), Some(LATEST))
    );
    assert_eq!(stored.get("keys").and_then(Json::as_str), Some("mac"));
    assert_eq!(stored.get("view").and_then(Json::as_str), Some("columns"));
    assert_eq!(
        stored.get("density").and_then(Json::as_str),
        Some("comfortable")
    );
}

fn menu_stamp(state: &Json) -> Option<f64> {
    state.get(MENU_VERSION).and_then(Json::as_f64)
}

fn holds_view_rows(state: &Json) -> (bool, bool) {
    let got = hidden(state);
    (
        got.iter().any(|id| id == "toggleHidden"),
        got.iter().any(|id| id == "toggleLangMarks"),
    )
}

fn holds_inspect_rows(state: &Json) -> (bool, bool) {
    let got = hidden(state);
    (
        got.iter().any(|id| id == "properties"),
        got.iter().any(|id| id == "permissions"),
    )
}

// Each release's shipped list with the stamp it wrote: a file that never changed Settings > Menus.
const SHIPPED_BY_RELEASE: &[(&str, &str)] = &[
    (
        "0.3.2",
        r#"{"menu":{"hidden":["delete","openTerminal","placeMenu","runScript","moveto","copyto","properties","permissions","copypath"]}}"#,
    ),
    (
        "0.3.5",
        r#"{"stateVersion":1,"menu":{"hidden":["delete","openTerminal","placeMenu","runScript","moveto","copyto","properties","permissions","copypath"]}}"#,
    ),
    (
        "0.3.7",
        r#"{"stateVersion":1,"menu":{"hidden":["delete","openTerminal","placeMenu","runScript","moveto","copyto","properties","permissions","copypath","extThumbs"]}}"#,
    ),
    (
        "0.3.9",
        r#"{"stateVersion":2,"menu":{"hidden":["delete","openTerminal","placeMenu","runScript","moveto","copyto","properties","permissions","copyAs","pasteAs","invertSelection","extThumbs"]}}"#,
    ),
    (
        "0.3.12",
        r#"{"stateVersion":3,"menu":{"hidden":["delete","openTerminal","placeMenu","runScript","moveto","copyto","properties","permissions","copyAs","pasteAs","invertSelection","extThumbs","run","openAsText"]}}"#,
    ),
    (
        "0.4.0",
        r#"{"stateVersion":4,"menu":{"hidden":["delete","openTerminal","placeMenu","runScript","moveto","copyto","properties","permissions","copyAs","pasteAs","invertSelection","extThumbs","run","openAsText","openAgent"]}}"#,
    ),
];

// A fresh install and every untouched shipped list show Properties and Permissions and keep the view rows off the file menu.
#[test]
fn a_fresh_install_and_every_untouched_shipped_list_show_properties_and_permissions() {
    let d = TestDir::new("uimigrate-inspect-fresh");
    let fresh = Store::at(&d.dir("state"), &d.dir("config")).read();
    assert_eq!(
        holds_inspect_rows(&fresh),
        (false, false),
        "{}",
        hidden(&fresh).join(",")
    );
    assert_eq!(holds_view_rows(&fresh), (true, true));
    assert_eq!(
        (stamp(&fresh), menu_stamp(&fresh)),
        (Some(LATEST), Some(2.0))
    );
    for (release, text) in SHIPPED_BY_RELEASE {
        let before = from_file(text);
        assert_eq!(
            holds_inspect_rows(&before),
            (false, false),
            "{release}: {}",
            hidden(&before).join(",")
        );
        assert_eq!(holds_view_rows(&before), (true, true), "{release}");
        assert_eq!(
            (stamp(&before), menu_stamp(&before)),
            (Some(LATEST), Some(2.0)),
            "{release}"
        );
        assert!(
            !hidden(&before).iter().any(|id| id == "placeMenu"),
            "{release}"
        );
    }
    // The rest of 0.4.0's own list stays hidden and in its order, and the two view rows follow it.
    assert_eq!(
        hidden(&from_file(SHIPPED_BY_RELEASE[5].1)),
        [
            "delete",
            "openTerminal",
            "runScript",
            "moveto",
            "copyto",
            "copyAs",
            "pasteAs",
            "invertSelection",
            "extThumbs",
            "run",
            "openAsText",
            "openAgent",
            "toggleHidden",
            "toggleLangMarks"
        ]
    );
}

// A list the operator changed is theirs: the step leaves every id where it stood.
#[test]
fn a_customised_list_keeps_the_order_of_its_remaining_menu_switches() {
    let lists = [
        // 0.4.0's list with Show Thumbnails switched on.
        r#"["delete","openTerminal","placeMenu","runScript","moveto","copyto","properties","permissions","copyAs","pasteAs","invertSelection","run","openAsText","openAgent"]"#,
        // 0.4.0's list with Compress switched off.
        r#"["delete","openTerminal","placeMenu","runScript","moveto","copyto","properties","permissions","copyAs","pasteAs","invertSelection","extThumbs","run","openAsText","openAgent","compress"]"#,
        // Permissions switched on, Properties left off.
        r#"["delete","openTerminal","placeMenu","runScript","moveto","copyto","properties","copyAs","pasteAs","invertSelection","extThumbs","run","openAsText","openAgent"]"#,
        r#"["properties","permissions"]"#,
        "[]",
    ];
    for list in lists {
        let text = format!(r#"{{"stateVersion":4,"menu":{{"hidden":{list}}}}}"#);
        let mut want = hidden(&patch(&text));
        want.retain(|id| {
            !matches!(
                id.as_str(),
                "placeMenu" | "properties" | "permissions" | "compress"
            )
        });
        assert_eq!(hidden(&from_file(&text)), want, "{list}");
    }
}

// After the one migration, hiding both rows again is the operator's choice and outlives every later launch.
#[test]
fn the_migration_writes_once_and_a_later_hide_stays_hidden() {
    let d = TestDir::new("uimigrate-inspect-settle");
    let s = store_with(&d, SHIPPED_BY_RELEASE[5].1);
    s.settle().expect("the first 0.4.1 launch");
    let stored = on_disk(&d);
    assert_eq!(
        (
            holds_inspect_rows(&stored),
            stamp(&stored),
            menu_stamp(&stored)
        ),
        ((false, false), Some(4.0), Some(2.0))
    );
    let mut again: Vec<Json> = hidden(&stored).into_iter().map(Json::Str).collect();
    again.extend([
        Json::Str("properties".into()),
        Json::Str("permissions".into()),
    ]);
    let rehide = Json::Obj(vec![(
        "menu".into(),
        Json::Obj(vec![("hidden".into(), Json::Arr(again))]),
    )]);
    s.update(&rehide).expect("hidden again in ui.json");
    s.settle().expect("the next launch");
    assert_eq!(
        holds_inspect_rows(&s.read()),
        (true, true),
        "a list carrying menuVersion 2 is the operator's"
    );
}

// 0.4.0 refuses a stateVersion above 4 and reads such a file as defaults, so 0.4.1 leaves the stamp at 4.
#[test]
fn a_0_4_1_file_stays_one_0_4_0_reads_and_writes() {
    let d = TestDir::new("uimigrate-inspect-downgrade");
    let s = store_with(&d, SHIPPED_BY_RELEASE[5].1);
    s.update(&patch(r#"{"view":"grid"}"#))
        .expect("a 0.4.1 write");
    let stored = on_disk(&d);
    assert_eq!(
        (stamp(&stored), menu_stamp(&stored)),
        (Some(4.0), Some(2.0))
    );
    assert!(
        !crate::uimigrate::newer_than_known(&stored),
        "the stamp 0.4.0 checks is one it knows"
    );
    assert!(
        crate::persistdoc::ui(&stored),
        "the file passes the check 0.4.0 runs before a read or a write"
    );
}

// What 0.4.0 writes back carries menuVersion as an unknown key, so the next 0.4.1 launch runs no step.
#[test]
fn a_file_back_from_0_4_0_resets_removed_switches_during_upgrade_to_two() {
    let back = r#"{"stateVersion":4,"menuVersion":1,"menu":{"hidden":["delete","openTerminal","placeMenu","runScript","moveto","copyto","properties","permissions","copyAs","pasteAs","invertSelection","extThumbs","run","openAsText","openAgent"]}}"#;
    assert_eq!(holds_inspect_rows(&from_file(back)), (false, false));
}

// A stamp below 1 has not had the step; the step runs and the stamp it leaves is 1, so it runs once.
#[test]
fn an_untouched_older_menu_runs_both_default_upgrades() {
    let text = r#"{"stateVersion":4,"menuVersion":0,"menu":{"hidden":["delete","openTerminal","placeMenu","runScript","moveto","copyto","properties","permissions","copyAs","pasteAs","invertSelection","extThumbs","run","openAsText","openAgent"]}}"#;
    let read = from_file(text);
    assert_eq!(
        (holds_inspect_rows(&read), menu_stamp(&read)),
        ((false, false), Some(2.0))
    );
}

// 0.4.0's whole list plus a number: without the string check its strings alone would read as untouched.
#[test]
fn a_hidden_list_with_a_non_string_passes_the_inspect_step_untouched() {
    let state = patch(
        r#"{"stateVersion":4,"menu":{"hidden":["delete","openTerminal","placeMenu","runScript","moveto","copyto","properties","permissions","copyAs","pasteAs","invertSelection","extThumbs","run","openAsText","openAgent",7]}}"#,
    );
    assert_eq!(
        crate::uimigrate::swap_0_4_1_rows(state.clone(), false),
        state
    );
}

// A file cannot say how its list got there, so a changed list equal to an untouched one reads as untouched.
#[test]
fn a_changed_list_equal_to_an_untouched_one_shows_the_rows() {
    // 0.3.12's list with Show Thumbnails switched on, which steps 3 and 4 turn into 0.3.0 to 0.3.5's untouched list.
    let read = from_file(
        r#"{"stateVersion":3,"menu":{"hidden":["delete","openTerminal","placeMenu","runScript","moveto","copyto","properties","permissions","copyAs","pasteAs","invertSelection","run","openAsText"]}}"#,
    );
    assert_eq!(
        holds_inspect_rows(&read),
        (false, false),
        "{}",
        hidden(&read).join(",")
    );
}

fn menu_patch(ids: &[String]) -> Json {
    Json::Obj(vec![(
        "menu".into(),
        Json::Obj(vec![(
            "hidden".into(),
            Json::Arr(ids.iter().cloned().map(Json::Str).collect()),
        )]),
    )])
}

fn version_one(ids: &[String]) -> String {
    let mut doc = menu_patch(ids);
    let Json::Obj(fields) = &mut doc else {
        unreachable!()
    };
    fields.extend([
        ("stateVersion".into(), Json::Num("4".into())),
        ("menuVersion".into(), Json::Num("1".into())),
    ]);
    jsondoc::render(&doc)
}

#[test]
fn upgraded_old_defaults_preserve_explicit_actions_hides_and_accept_older_thumbnail_defaults() {
    let shipped = hidden(&crate::uischema::defaults());
    for older_than_036 in [false, true] {
        let mut previous = shipped.clone();
        if older_than_036 {
            previous.retain(|id| id != "extThumbs");
        }
        previous.push("placeMenu".into());
        previous.reverse();
        let state = from_file(&version_one(&previous));
        assert_eq!(menu_stamp(&state), Some(2.0));
        assert_eq!(hidden(&state), shipped);

        previous.extend(["actions".into(), "actions".into()]);
        let state = from_file(&version_one(&previous));
        let mut expected = shipped.clone();
        expected.push("actions".into());
        assert_eq!(hidden(&state), expected);
    }
}

#[test]
fn settling_a_custom_menu_then_hiding_move_and_copy_does_not_migrate_again() {
    use flea::ui_logic_settings_pages::menus::toggle;
    let d = TestDir::new("uimigrate-edit-after-settle");
    let mut previous = hidden(&crate::uischema::defaults());
    previous.retain(|id| !matches!(id.as_str(), "moveto" | "copyto"));
    previous.push("placeMenu".into());
    let store = store_with(&d, &version_one(&previous));

    store.settle().unwrap();
    let settled = hidden(&on_disk(&d));
    assert_eq!(menu_stamp(&on_disk(&d)), Some(2.0));
    let toggled = toggle(&settled, &["moveto", "copyto"]);
    store.update(&menu_patch(&toggled)).unwrap();
    assert_eq!(hidden(&store.read()), toggled);
    let before = fs::metadata(store.file()).unwrap().ino();
    store.settle().unwrap();
    assert_eq!(fs::metadata(store.file()).unwrap().ino(), before);
    let read = store.read();
    assert_eq!(menu_stamp(&read), Some(2.0));
    assert!(!hidden(&read).iter().any(|id| id == "placeMenu"));
    assert_eq!(hidden(&read), toggled);
}

#[test]
fn removed_switches_and_the_dead_rclone_switch_leave_no_hidden_rows() {
    use flea::ui_logic_context_menus::rows::is_hidden;
    let hidden_ids = [
        "compress",
        "taildrop",
        "placeMenu",
        "rclone",
        "sendRclone",
        "actions",
        "runScript",
    ]
    .map(String::from);
    let state = from_file(&version_one(&hidden_ids));
    assert_eq!(menu_stamp(&state), Some(2.0));
    assert_eq!(hidden(&state), ["actions", "runScript"]);
    let manual =
        from_file(r#"{"stateVersion":4,"menuVersion":2,"menu":{"hidden":["compress","rclone"]}}"#);
    assert!(is_hidden(&hidden(&manual), "compress"));
    assert!(!is_hidden(&hidden(&manual), "sendRclone"));
}

#[test]
fn a_customised_0_4_1_menu_keeps_hidden_view_rows_after_settling() {
    let d = TestDir::new("uimigrate-custom-view-rows");
    let ids = [
        "toggleHidden",
        "compress",
        "extThumbs",
        "placeMenu",
        "openTerminal",
        "toggleLangMarks",
    ]
    .map(String::from);
    let store = store_with(&d, &version_one(&ids));

    store.settle().unwrap();
    let stored = on_disk(&d);
    assert_eq!(menu_stamp(&stored), Some(2.0));
    assert_eq!(
        hidden(&stored),
        [
            "toggleHidden",
            "extThumbs",
            "openTerminal",
            "toggleLangMarks"
        ]
    );
}
