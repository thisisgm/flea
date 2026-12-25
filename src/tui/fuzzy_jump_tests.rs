//! Exercise real key dispatch and the backend wire with the same sparse listing as Filter.
use super::*;

fn reply(m: &mut Model, w: &mut wire::Wire, id: usize, query: &str, listing: usize) {
    let line = format!(
        r#"{{"t":"fuzzyjumped","id":{id},"query":"{query}","listing":{listing},"n":{LARGE},"rows":[1,99999],"best":1}}"#
    );
    m.receive(jsondoc::parse(&line).unwrap(), w).unwrap();
}

#[test]
fn jump_keeps_marks_and_fetches_only_a_viewport_then_cycles_after_enter() {
    let (mut w, reader) = wire::echo_wire();
    let mut m = large(&mut w);
    m.height = 3;
    m.selected.extend([0, 1]);
    m.remember_selection();
    typed(&mut m, &mut w, ";n");
    let sent = drain(&mut w);
    let ask = sent.iter().find(|v| text(v, "c") == "fuzzyjump").unwrap();
    assert_eq!(text(ask, "query"), "n");
    press(&mut m, &mut w, Key::named("Return", ""));
    assert!(m.editor.is_none());
    reply(&mut m, &mut w, count(ask, "id"), "n", 1);
    assert_eq!(m.cursor, 99999);
    assert_eq!(windows(&drain(&mut w)), [(99997, 3)]);
    rows(&mut m, &mut w, 99997, &["x", "y", "needle"]);
    assert_eq!(m.visible(), [99997, 99998, 99999]);
    assert_eq!(m.selected.iter().copied().collect::<Vec<_>>(), [0, 1]);
    assert!(m.selected_rows.contains_key(&0));
    typed(&mut m, &mut w, "n");
    assert_eq!(m.cursor, 1);
    press(&mut m, &mut w, Key::character('N', "shift"));
    assert_eq!(m.cursor, 99999);
    press(&mut m, &mut w, Key::named("Escape", ""));
    assert!(!m.fuzzy.contains(1));
    assert_eq!(m.cursor, 99999);
    assert_eq!(m.selected.len(), 2);
    assert!(drain(&mut w).iter().all(|v| text(v, "c") == "window"));
    wire::finish(w, reader);
}

#[test]
fn jump_rejects_old_replies_and_highlights_only_matching_names() {
    let (mut w, reader) = wire::echo_wire();
    let mut m = large(&mut w);
    w.listing = Some(7);
    typed(&mut m, &mut w, ";n");
    press(&mut m, &mut w, Key::named("Escape", ""));
    typed(&mut m, &mut w, ";n");
    reply(&mut m, &mut w, 1, "n", 7);
    reply(&mut m, &mut w, 2, "n", 6);
    reply(&mut m, &mut w, 2, "other", 7);
    assert_eq!(m.cursor, 0);
    reply(&mut m, &mut w, 2, "n", 7);
    assert_eq!(m.cursor, 99999);
    let theme = Theme::from_text("");
    m.top = 0;
    let frame =
        crate::tui::render::frame(&m, &theme, &Map::load(), 130, 31, std::time::Duration::ZERO);
    assert!(
        frame.contains(&format!("{}one", theme.match_fill)),
        "{}",
        plain(&frame)
    );
    assert!(plain(&frame).contains("alpha"));
    assert!(plain(&frame).contains("2 / 2"));
    press(&mut m, &mut w, Key::named("Backspace", ""));
    assert!(!m.fuzzy.contains(1));
    m.invalidate_rows();
    assert!(m.editor.is_none());
    wire::finish(w, reader);
}

#[test]
fn jump_respects_a_standing_filter_and_escape_leaves_it_in_place() {
    let (mut w, reader) = wire::echo_wire();
    let mut m = answered(&mut w, "one", "[1]");
    typed(&mut m, &mut w, ";n");
    reply(&mut m, &mut w, 1, "n", 1);
    assert!(m.fuzzy.contains(1));
    assert!(!m.fuzzy.contains(99999));
    press(&mut m, &mut w, Key::named("Escape", ""));
    assert_eq!(m.filter, "one");
    assert_eq!(m.visible(), [1]);
    wire::finish(w, reader);
}

#[test]
fn jump_keys_leave_legacy_line_feed_and_yazi_shell_alone() {
    let map = Map::load();
    let mut decoder = crate::tui::input::Decoder::default();
    let ctrl_j = decoder.feed(b"\x1b[106;5u", false);
    assert_eq!(decoder.feed(b"\n", false), [Key::named("Return", "")]);
    for preset in ["default", "vim", "mac", "windows", "commander", "yazi"] {
        assert_eq!(map.action(&ctrl_j[0], preset), "jumpTo", "{preset}");
        assert_eq!(
            map.in_context(&Key::character('n', ""), preset, "menu"),
            "copyName"
        );
        let action = map.action(&Key::character(';', ""), preset);
        if preset == "yazi" {
            assert!(action.starts_with("unsupported:Shell"));
        } else {
            assert_eq!(action, "jumpTo", "{preset}");
        }
    }
}

#[test]
fn no_matches_leave_cursor_and_selection_and_return_normal_shortcuts() {
    let (mut w, reader) = wire::echo_wire();
    let mut m = large(&mut w);
    m.cursor = 1;
    m.selected.insert(0);
    typed(&mut m, &mut w, ";nz");
    reply(&mut m, &mut w, 1, "n", 1);
    assert_eq!(m.cursor, 1);
    m.receive(
        jsondoc::parse(
            r#"{"t":"fuzzyjumped","id":2,"query":"nz","n":100000,"rows":[],"best":null}"#,
        )
        .unwrap(),
        &mut w,
    )
    .unwrap();
    assert_eq!(crate::tui::fuzzy_jump::counter(&m), "0 / 0");
    press(&mut m, &mut w, Key::named("Return", ""));
    typed(&mut m, &mut w, "nN");
    assert_eq!(m.cursor, 1);
    assert!(m.selected.contains(&0));
    typed(&mut m, &mut w, ":");
    assert_eq!(m.editor.as_ref().unwrap().kind, "path");
    assert!(m.fuzzy.query.is_empty());
    press(&mut m, &mut w, Key::named("Escape", ""));
    typed(&mut m, &mut w, "/");
    assert_eq!(m.editor.as_ref().unwrap().kind, "filter");
    wire::finish(w, reader);
}

#[test]
fn same_folder_relist_keeps_jump_prompt_open_and_requeries() {
    let (mut w, reader) = wire::echo_wire();
    let mut m = large(&mut w);
    typed(&mut m, &mut w, ";r");
    let first_id = count(
        drain(&mut w).iter().find(|v| text(v, "c") == "fuzzyjump").unwrap(),
        "id",
    );
    m.receive(jsondoc::parse(r#"{"t":"changed","path":"/large"}"#).unwrap(), &mut w).unwrap();
    assert!(m.pending.is_some());
    drain(&mut w);
    m.receive(
        jsondoc::parse(&format!(r#"{{"t":"listed","path":"/large","n":{LARGE},"listing":2}}"#)).unwrap(),
        &mut w,
    )
    .unwrap();
    assert_eq!(m.editor.as_ref().unwrap().kind, "jumpTo");
    assert_eq!(m.editor.as_ref().unwrap().value, "r");
    let sent = drain(&mut w);
    let ask = sent.iter().find(|v| text(v, "c") == "fuzzyjump").unwrap();
    assert_eq!(text(ask, "query"), "r");
    assert!(count(ask, "id") > first_id);
    typed(&mut m, &mut w, "dd");
    assert_eq!(m.editor.as_ref().unwrap().value, "rdd");
    assert!(drain(&mut w).iter().all(|v| text(v, "c") != "trash"));
    wire::finish(w, reader);
}

#[test]
fn inflight_jump_holds_actions_and_guards_receive_and_cycle() {
    let (mut w, reader) = wire::echo_wire();
    let mut m = large(&mut w);
    typed(&mut m, &mut w, ";n");
    let id = count(
        drain(&mut w).iter().find(|v| text(v, "c") == "fuzzyjump").unwrap(),
        "id",
    );
    press(&mut m, &mut w, Key::named("Return", ""));
    assert!(m.fuzzy.waiting());
    for k in [
        Key::character('d', ""),
        Key::character('d', ""),
        Key::named("Return", ""),
        Key::character('r', ""),
        Key::character('v', ""),
    ] {
        press(&mut m, &mut w, k);
    }
    assert!(m.selected.is_empty());
    assert!(m.editor.is_none());
    assert!(m.key_arm.is_empty());
    assert!(drain(&mut w).is_empty());
    m.pending = Some(m.path.clone());
    reply(&mut m, &mut w, id, "n", 1);
    assert_eq!(m.cursor, 0);
    m.pending = None;
    m.held = true;
    reply(&mut m, &mut w, id, "n", 1);
    assert_eq!(m.cursor, 0);
    m.held = false;
    reply(&mut m, &mut w, id, "n", 1);
    assert_eq!(m.cursor, 99999);
    m.pending = Some(m.path.clone());
    typed(&mut m, &mut w, "n");
    assert_eq!(m.cursor, 99999);
    m.pending = None;
    // Kitty Shift+n (mods == "shift", text == "n") cycles backwards.
    press(&mut m, &mut w, Key::character('n', "shift"));
    assert_eq!(m.cursor, 1);
    wire::finish(w, reader);
}

#[test]
fn wire_validation_filter_wait_and_tab_close_safety() {
    let (mut w, reader) = wire::echo_wire();
    let mut m = large(&mut w);
    w.listing = Some(0);
    typed(&mut m, &mut w, ";n");
    let id = count(
        drain(&mut w).iter().find(|v| text(v, "c") == "fuzzyjump").unwrap(),
        "id",
    );
    // Missing "listing" must be rejected even when w.listing is Some(0).
    let missing_listing = format!(
        r#"{{"t":"fuzzyjumped","id":{id},"query":"n","n":{LARGE},"rows":[1],"best":0}}"#
    );
    m.receive(jsondoc::parse(&missing_listing).unwrap(), &mut w).unwrap();
    assert!(m.fuzzy.waiting());
    // Unanswered standing filter must not land unfiltered rows.
    m.filter = "one".into();
    let valid_listing = format!(
        r#"{{"t":"fuzzyjumped","id":{id},"query":"n","listing":0,"n":{LARGE},"rows":[1],"best":0}}"#
    );
    m.receive(jsondoc::parse(&valid_listing).unwrap(), &mut w).unwrap();
    assert!(m.fuzzy.waiting());
    m.filter.clear();
    // Negative/float indices are ignored, unsorted/duplicate rows are sorted/deduped, best:-1 does not coerce to 0.
    let messy = format!(
        r#"{{"t":"fuzzyjumped","id":{id},"query":"n","listing":0,"n":{LARGE},"rows":[-1,1.5,99999,1,1],"best":-1}}"#
    );
    m.receive(jsondoc::parse(&messy).unwrap(), &mut w).unwrap();
    assert!(!m.fuzzy.waiting());
    assert!(m.fuzzy.contains(1) && m.fuzzy.contains(99999) && !m.fuzzy.contains(0));
    assert_eq!(m.cursor, 1);
    press(&mut m, &mut w, Key::named("Return", ""));
    // tabClose clears active jump so it cannot carry over onto a surviving tab on the same folder.
    m.tabs.push(crate::tui::model::Tab {
        path: m.path.clone(),
        cursor: 0,
        back: Vec::new(),
        forward: Vec::new(),
    });
    m.tab = 1;
    actions::act(&mut m, "tabClose", &mut w).unwrap();
    assert!(m.fuzzy.query.is_empty());
    drain(&mut w);
    m.receive(
        jsondoc::parse(&format!(r#"{{"t":"listed","path":"/large","n":{LARGE},"listing":1}}"#)).unwrap(),
        &mut w,
    )
    .unwrap();
    assert!(drain(&mut w).iter().all(|v| text(v, "c") != "fuzzyjump"));
    wire::finish(w, reader);
}
