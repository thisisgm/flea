use super::{
    r12::{paint, start_settled_contents, tracked_model},
    r6::{receive, send},
    CLOCK,
};
use crate::jsondoc;
use crate::tui::{
    action_key_tests::drain,
    input::Key,
    keymap::Map,
    relist::replay_keys,
    wire::{self, text},
};
use std::time::Instant;

#[test]
fn loop4_r18_tui_empty_history_keeps_same_folder_refresh_replay() {
    CLOCK.set(Some(Instant::now()));

    for key in ['H', 'L'] {
        let (mut m, mut wire, reader, mut screen) = tracked_model(
            80,
            10,
            false,
            2,
            r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"alpha.txt","s":10,"source":"1:10:32768"},{"n":"beta.txt","s":20,"source":"1:20:32768"}]}"#,
        );
        let _ = paint(&mut screen, &mut m, 80, 10);
        assert!(m.back.is_empty() && m.forward.is_empty());

        send(&mut m, &mut wire, [Key::character(key, "")]);
        assert!(
            m.navigation_before.is_none(),
            "{key} on empty history stack must not save navigation_before"
        );

        m.refresh(&mut wire).unwrap();
        assert!(
            m.relist.input.is_active(),
            "same-folder refresh after empty {key} must keep input buffering active"
        );
        send(&mut m, &mut wire, [Key::named("Down", "")]);
        assert_eq!(m.cursor, 0, "key must stay buffered while refresh is pending");

        receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":2,"n":2}"#);
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"alpha.txt","s":10,"source":"1:10:32768"},{"n":"beta.txt","s":20,"source":"1:20:32768"}]}"#,
        );
        assert!(
            replay_keys(&mut m, &Map::load(), &mut wire).unwrap(),
            "buffered key must replay after rows land (after empty {key})"
        );
        assert_eq!(m.cursor, 1, "replayed Down must advance cursor to row 1");
        wire::finish(wire, reader);
    }
}

#[test]
fn loop4_r18_tui_complete_whitespace_filename_exposed_while_truncated_refused() {
    CLOCK.set(Some(Instant::now()));

    // 1. Single-space filename " " fits completely at 18x6 (preview on, middle=6, name_width=2).
    {
        let (mut m, mut wire, reader, mut screen) = tracked_model(
            18,
            6,
            true,
            1,
            r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":" ","s":10,"source":"1:10:32768"}]}"#,
        );
        let _ = paint(&mut screen, &mut m, 18, 6);
        assert!(
            screen.drawn_surface().cursor_drawn(),
            "complete single-space filename must certify its row"
        );
        drain(&mut wire);

        send(&mut m, &mut wire, [Key::character('d', ""), Key::character('d', "")]);
        let trash = drain(&mut wire)
            .into_iter()
            .find(|l| text(l, "c") == "trash")
            .expect("dd on complete single-space filename must send trash");
        assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[0]").unwrap()));

        send(&mut m, &mut wire, [Key::character('m', "")]);
        assert!(
            m.relist.input.take_menu_target().is_some(),
            "file menu on complete single-space filename must capture proven target"
        );
        wire::finish(wire, reader);
    }

    // 2. Truncated leading-space filename "   longname.txt" at 18x6 renders " ..." and stays refused.
    {
        let (mut m, mut wire, reader, mut screen) = tracked_model(
            18,
            6,
            true,
            1,
            r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"   longname.txt","s":10,"source":"1:10:32768"}]}"#,
        );
        let _ = paint(&mut screen, &mut m, 18, 6);
        assert!(
            !screen.drawn_surface().cursor_drawn(),
            "truncated leading-space filename must not certify its row"
        );
        drain(&mut wire);

        send(&mut m, &mut wire, [Key::character('d', ""), Key::character('d', "")]);
        assert!(m.key_arm.is_empty());
        assert!(
            drain(&mut wire).iter().all(|l| text(l, "c") != "trash"),
            "dd on truncated leading-space filename must send zero trash"
        );

        send(&mut m, &mut wire, [Key::character('m', "")]);
        assert!(
            m.relist.input.take_menu_target().is_none(),
            "file menu on truncated leading-space filename must withhold target proof"
        );
        wire::finish(wire, reader);
    }
}

#[test]
fn loop4_r18_tui_replayed_editor_clears_stale_queued_editor_on_next_refresh() {
    CLOCK.set(Some(Instant::now()));

    let (mut m, mut wire, reader, mut screen) = tracked_model(
        80,
        10,
        false,
        2,
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"alpha.txt","s":10,"source":"1:10:32768"},{"n":"xy.txt","s":20,"source":"1:20:32768"}]}"#,
    );
    let _ = paint(&mut screen, &mut m, 80, 10);

    // 1. Queue /x during a same-folder refresh and let replay open the filter editor.
    m.refresh(&mut wire).unwrap();
    send(&mut m, &mut wire, [Key::character('/', ""), Key::character('x', "")]);
    assert!(m.editor.is_none(), "/x must buffer while first refresh is pending");

    receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":2,"n":2}"#);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"alpha.txt","s":10,"source":"1:10:32768"},{"n":"xy.txt","s":20,"source":"1:20:32768"}]}"#,
    );
    assert!(replay_keys(&mut m, &Map::load(), &mut wire).unwrap());
    assert_eq!(
        m.editor.as_ref().map(|e| (e.kind, e.value.as_str())),
        Some(("filter", "x"))
    );

    // 2. Start a second pending refresh while the filter editor is open.
    m.refresh(&mut wire).unwrap();
    assert!(m.pending.is_some());

    // y must reach the live editor immediately, and Escape must close it immediately.
    send(&mut m, &mut wire, [Key::character('y', "")]);
    assert_eq!(
        m.editor.as_ref().map(|e| e.value.as_str()),
        Some("xy"),
        "y must dispatch directly to the live editor while a refresh is pending"
    );

    send(&mut m, &mut wire, [Key::named("Escape", "")]);
    assert!(
        m.editor.is_none(),
        "Escape must close the live editor immediately without waiting for the listing reply"
    );
    wire::finish(wire, reader);
}

#[test]
fn loop4_r19_tui_dropped_control_char_whitespace_and_gutter_names_refused() {
    CLOCK.set(Some(Instant::now()));

    // 1. Whitespace + dropped control char (" \n") must not certify its row.
    {
        let (mut m, mut wire, reader, mut screen) = tracked_model(
            80,
            10,
            false,
            1,
            r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":" \n","s":10,"source":"1:10:32768"}]}"#,
        );
        let _ = paint(&mut screen, &mut m, 80, 10);
        assert!(
            !screen.drawn_surface().cursor_drawn(),
            "whitespace filename with dropped control char must not certify its row"
        );
        drain(&mut wire);

        send(&mut m, &mut wire, [Key::character('d', ""), Key::character('d', "")]);
        assert!(m.key_arm.is_empty());
        assert!(
            drain(&mut wire).iter().all(|l| text(l, "c") != "trash"),
            "dd on whitespace+control filename must send zero trash"
        );

        send(&mut m, &mut wire, [Key::character('m', "")]);
        assert!(
            m.relist.input.take_menu_target().is_none(),
            "file menu on whitespace+control filename must withhold target proof"
        );
        wire::finish(wire, reader);
    }

    // 2. Control-only leaf ("\n") in contents search with gutter padding (line 1000 -> pad=3) must not certify.
    for (path_json, path_hex) in [(r#"\n"#, "0a"), (r#"sub/\n"#, "7375622f0a")] {
        let matches = format!(
            r#"{{"t":"contentsmatches","gen":GEN,"listing":1,"start":0,"matches":[{{"row":0,"path":"{path_json}","pathBytes":"{path_hex}","lineNo":1000,"line":"needle","operable":true}}]}}"#
        );
        let rows = format!(
            r#"{{"t":"rows","gen":GEN,"listing":1,"start":0,"rows":[{{"n":"{path_json}","s":10,"source":"1:10:32768"}}]}}"#
        );
        let (mut m, mut wire, reader, mut screen, _g) =
            start_settled_contents(80, 10, 1, &matches, &rows);
        let _ = paint(&mut screen, &mut m, 80, 10);
        assert!(
            !screen.drawn_surface().cursor_drawn(),
            "control-only contents leaf ({path_json}) behind gutter padding must not certify its row"
        );
        drain(&mut wire);

        send(&mut m, &mut wire, [Key::character('d', ""), Key::character('d', "")]);
        assert!(m.key_arm.is_empty());
        assert!(
            drain(&mut wire).iter().all(|l| text(l, "c") != "trash"),
            "dd on control-only contents leaf ({path_json}) must send zero trash"
        );

        send(&mut m, &mut wire, [Key::character('m', "")]);
        assert!(
            m.relist.input.take_menu_target().is_none(),
            "file menu on control-only contents leaf ({path_json}) must withhold target proof"
        );
        wire::finish(wire, reader);
    }

    // 3. Controls: "a\nb" (visible non-whitespace + control char) and " " (complete space, zero dropped chars) stay certified.
    for (name_json, label) in [(r#"a\nb"#, "visible+control"), (" ", "complete single space")] {
        let rows = format!(
            r#"{{"t":"rows","listing":1,"start":0,"rows":[{{"n":"{name_json}","s":10,"source":"1:10:32768"}}]}}"#
        );
        let (mut m, mut wire, reader, mut screen) = tracked_model(80, 10, false, 1, &rows);
        let _ = paint(&mut screen, &mut m, 80, 10);
        assert!(
            screen.drawn_surface().cursor_drawn(),
            "{label} filename must stay certified"
        );
        drain(&mut wire);

        send(&mut m, &mut wire, [Key::character('d', ""), Key::character('d', "")]);
        let trash = drain(&mut wire)
            .into_iter()
            .find(|l| text(l, "c") == "trash")
            .unwrap_or_else(|| panic!("dd on {label} filename must send trash"));
        assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[0]").unwrap()));
        wire::finish(wire, reader);
    }
}
