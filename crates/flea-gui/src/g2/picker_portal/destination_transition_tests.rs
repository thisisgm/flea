//! Destination changes and queued actions while the naming card owns the picker.
use super::super::{
    ey313_tests::draw, picker_keyboard_tests::commit_path, side_button_tests::landed,
};
use super::*;

#[gpui::test]
fn dismissed_create_needs_a_fresh_answer_after_success_or_refusal(cx: &mut TestAppContext) {
    for request in [DIRECTORY, SAVE_FILES] {
        for made in [true, false] {
            let mut f = empty(cx, request);
            keys(&mut f, "ctrl-shift-n enter escape");
            assert!(f.cx.debug_bounds(CARD).is_none());
            click(&mut f, "picker-answer");
            f.update(|p, cx| p.accept(cx));
            assert_eq!(
                f.checks.sent(),
                [r#"{"c":"mkdir","path":"/d","name":"New Folder"}"#]
            );
            assert!(!f.read(|p| p.can_accept()));
            assert!(f.written().is_none());

            let (path, uri) = if made {
                f.checks.say(Line::Reply(
                    r#"{"t":"made","ok":true,"path":"/d/New Folder"}"#.into(),
                ));
                f.cx.run_until_parked();
                landed(&mut f, "/d/New Folder");
                ("/d/New Folder", "file:///d/New%20Folder")
            } else {
                f.checks.say(Line::Reply(
                    r#"{"t":"error","where":"mkdir","msg":"permission denied"}"#.into(),
                ));
                f.cx.run_until_parked();
                assert!(f.read(|p| p.message.as_ref().is_some_and(|m| m.error)));
                ("/d", "file:///d")
            };
            assert_eq!(f.read(|p| p.listing.location.clone()), path);
            assert_eq!(f.checks.sent().len(), 1);
            assert!(f.written().is_none());
            click(&mut f, "picker-answer");
            let id = f.read(|p| p.mark_request);
            assert!(id > 0);
            assert!(f.checks.sent()[1]
                .contains(&format!(r#""op":"mark","path":"{path}","directory":true"#)));
            f.checks.say(Line::Reply(format!(
                r#"{{"t":"picker","id":{id},"op":"mark","ok":true,"marks":[{{"path":"{path}","bytes":0}}],"removed":0}}"#
            )));
            f.settle(|f| f.written().is_some());
            assert_eq!(
                f.written().unwrap(),
                format!(r#"{{"response":0,"uris":["{uri}"],"filter":-1}}"#)
            );
        }
    }
}

#[gpui::test]
fn pending_create_blocks_replace_but_leaves_cancel_available(cx: &mut TestAppContext) {
    let mut f = empty(cx, r#"{"mode":"save","folder":"/d","name":"a.txt"}"#);
    f.checks.say(Line::Reply(r#"{"t":"picker","id":1,"op":"save","ok":true,"review":1,"path":"/d/a.txt","collision":true}"#.into()));
    f.cx.run_until_parked();
    click(&mut f, "picker-answer");
    assert!(f.read(|p| p.accept_state().collision_review()));
    keys(&mut f, "ctrl-shift-n enter escape");
    assert!(f.read(|p| p.chrome.folder_request.is_some()));
    click(&mut f, "picker-answer");
    f.update(|p, cx| p.replace(cx));
    assert_eq!(f.checks.sent().len(), 2);
    click(&mut f, "picker-cancel");
    f.settle(|f| f.written().is_some());
    assert_eq!(f.written().as_deref(), Some(r#"{"response":1}"#));
}

#[gpui::test]
fn folder_button_exposes_a_named_click_and_rechecks_it_after_disabling(cx: &mut TestAppContext) {
    use flea::jsondoc::{self, Json};
    let mut f = empty(cx, DIRECTORY);
    f.cx.simulate_accessibility_activation();
    let label = f.read(|p| p.labels.new_folder.clone().unwrap());
    let click = super::super::folder_button::folder_click(f.picker.downgrade());
    for enabled in [true, false] {
        draw(&mut f);
        f.cx.update(|window, _| {
            let tree = jsondoc::parse(&window.debug_a11y_tree_json().unwrap()).unwrap();
            let aria = tree
                .get("nodes")
                .and_then(Json::as_object)
                .unwrap()
                .iter()
                .filter_map(|(_, node)| node.get("aria"))
                .find(|aria| aria.get("label").and_then(Json::as_str) == Some(label.as_ref()))
                .expect("named New Folder button");
            assert_eq!(aria.get("role").and_then(Json::as_str), Some("Button"));
            let actions = aria
                .get("on_action")
                .and_then(Json::as_array)
                .unwrap_or_default();
            assert_eq!(
                actions
                    .iter()
                    .any(|action| action.as_str() == Some("Click")),
                enabled
            );
        });
        f.cx.update(|window, cx| click(None, window, cx));
        f.cx.run_until_parked_with_frame();
        assert_eq!(f.cx.debug_bounds(CARD).is_some(), enabled);
        if enabled {
            keys(&mut f, "enter escape");
        }
    }
    assert_eq!(f.checks.sent().len(), 1);
}

#[gpui::test]
fn watch_refresh_keeps_the_name_but_a_stale_parent_cannot_create(cx: &mut TestAppContext) {
    let mut f = empty(cx, DIRECTORY);
    keys(&mut f, "ctrl-shift-n");
    f.cx.simulate_input("Trip");
    f.listing
        .say(Line::Reply(r#"{"t":"changed","path":"/d"}"#.into()));
    f.cx.run_until_parked_with_frame();
    assert!(f.cx.debug_bounds(CARD).is_some());
    landed(&mut f, "/d");
    f.update(|p, _| p.chrome.folder_parent = "/old".into());
    keys(&mut f, "enter");
    assert!(f.checks.sent().is_empty());
    f.update(|p, _| p.chrome.folder_parent = "/d".into());
    keys(&mut f, "enter");
    assert_eq!(
        f.checks.sent(),
        [r#"{"c":"mkdir","path":"/d","name":"Trip"}"#]
    );
}

#[gpui::test]
fn new_folder_waits_for_both_the_path_peek_and_destination_listing(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d","directory":true}"#, None);
    landed(&mut f, "/d");
    commit_path(&mut f, "/other");
    let blocked = |f: &mut Fixture| {
        f.cx.simulate_keystrokes("ctrl-shift-n");
        let button = f.cx.debug_bounds("picker-new-folder").unwrap().center();
        f.cx.simulate_click(button, Modifiers::none());
        f.cx.run_until_parked();
        assert!(f.read(|p| p.chrome.folder.is_none()));
    };
    blocked(&mut f);
    f.listing.say(Line::Reply(
        r#"{"t":"peeked","path":"/other","first":0,"mode":16877,"n":0,"rows":[]}"#.into(),
    ));
    f.settle(|f| f.read(|p| p.listing.location == "/other"));
    blocked(&mut f);
    landed(&mut f, "/other");
    assert!(f.cx.debug_bounds("picker-folder-card").is_none());
    assert!(f.checks.sent().is_empty());
    f.cx.simulate_keystrokes("ctrl-shift-n");
    f.cx.simulate_input("Trip");
    f.cx.simulate_keystrokes("enter");
    assert_eq!(
        f.checks.sent(),
        [r#"{"c":"mkdir","path":"/other","name":"Trip"}"#]
    );
}

#[gpui::test]
fn accessibility_tracks_the_picker_new_folder_name(cx: &mut TestAppContext) {
    use crate::accessibility::text::tests::focused_entry;
    let mut fixture = empty(cx, DIRECTORY);
    fixture.cx.simulate_accessibility_activation();
    keys(&mut fixture, "ctrl-shift-n");
    focused_entry(&mut fixture.cx, Some("New Folder"));
    fixture.cx.simulate_input("Résumé");
    focused_entry(&mut fixture.cx, Some("Résumé"));
    assert!(fixture.checks.sent().is_empty());
}
