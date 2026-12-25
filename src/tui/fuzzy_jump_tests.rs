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
