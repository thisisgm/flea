// A jump against the rest of the terminal: a list out, a list that fails, a closing tab, and a malformed answer.
use super::*;
use std::path::PathBuf;

fn reply(m: &mut Model, w: &mut Wire, line: &str) {
    m.receive(parse(line).unwrap(), w).unwrap();
}
// The large folder with "report" typed and its last answer in hand, not yet read, the cursor on row 7.
fn asked(folder: &Folder, w: &mut Wire) -> (Model, Json) {
    let mut m = folder.open(w);
    m.cursor = 7;
    typed(&mut m, w, ";report");
    let answer = folder.answer(drain(w).last().unwrap());
    (m, answer)
}
fn relist(m: &mut Model, w: &mut Wire) {
    m.open(m.path.clone(), w).unwrap();
    assert!(m.pending.is_some() && m.restore_cursor == Some(m.cursor), "the list out holds the cursor to put back");
}
fn delete_is_refused(m: &mut Model, w: &mut Wire) {
    named(m, w, "Delete");
    let sent = drain(w);
    assert!(!commands(&sent).contains(&"trash") && m.menu_action.is_empty(), "{sent:?}");
}

#[test]
fn an_answer_read_before_the_relist_lands_still_reaches_its_match() {
    let (mut w, reader) = wire::echo_wire();
    let folder = Folder::large();
    for changed in [false, true] {
        let (mut m, answer) = asked(&folder, &mut w);
        named(&mut m, &mut w, "Return");
        if changed { m.folder_changed(&mut w).unwrap(); } else { relist(&mut m, &mut w); }
        assert_eq!((m.pending.is_some(), m.restore_cursor), (true, Some(7)));
        m.receive(answer, &mut w).unwrap();
        assert_eq!((m.cursor, m.fuzzy_jump.holds()), (7, true), "the answer waits for the list");
        delete_is_refused(&mut m, &mut w);
        folder.listed(&mut m, &mut w);
        assert!(m.fuzzy_jump.holds(), "no action runs on the row the list put back");
        named(&mut m, &mut w, "Delete");
        let sent = folder.serve(&mut m, &mut w);
        assert!(!commands(&sent).contains(&"trash"), "{sent:?}");
        assert_eq!((m.cursor, m.fuzzy_jump.holds(), counter(&m).as_str()), (40_000, false, "3 / 4"));
        named(&mut m, &mut w, "Delete");
        let trashed = drain(&mut w);
        let rows = trashed.iter().find(|v| text(v, "c") == "trash").and_then(|v| v.get("rows")?.as_array()?.first()?.as_f64());
        assert_eq!(rows, Some(40_000.0), "Delete takes the match: {trashed:?}");
    }
    wire::finish(w, reader);
}

#[test]
fn a_relist_asks_for_the_jump_itself_and_moves_once() {
    let (mut w, reader) = wire::echo_wire();
    let folder = Folder::large();
    let (mut m, answer) = asked(&folder, &mut w);
    relist(&mut m, &mut w);
    m.receive(answer, &mut w).unwrap();
    folder.listed(&mut m, &mut w);
    let sent = folder.serve(&mut m, &mut w);
    assert_eq!(commands(&sent).iter().filter(|c| **c == "fuzzyjump").count(), 1, "one request per list");
    assert_eq!(m.cursor, 40_000);
    // The jump landed, so the next refresh leaves the cursor where the user puts it.
    m.cursor = 3;
    relist(&mut m, &mut w);
    folder.listed(&mut m, &mut w);
    folder.serve(&mut m, &mut w);
    assert_eq!((m.cursor, counter(&m).as_str()), (3, "1 / 4"));
    wire::finish(w, reader);
}

#[test]
fn a_step_waits_out_a_relist_from_the_line_and_from_the_listing() {
    let (mut w, reader) = wire::echo_wire();
    let folder = Folder::large();
    let mut m = stood(&folder, &mut w);
    relist(&mut m, &mut w);
    typed(&mut m, &mut w, "nN");
    step(&mut m, true, &mut w).unwrap();
    assert_eq!(m.cursor, 40_000, "n and N wait");
    folder.listed(&mut m, &mut w);
    folder.serve(&mut m, &mut w);
    typed(&mut m, &mut w, ";");
    for key in [Key::named("Down", ""), Key::named("Up", ""), Key::character('n', "ctrl"), Key::character('p', "ctrl")] {
        relist(&mut m, &mut w);
        press(&mut m, &mut w, key.clone());
        assert_eq!(m.cursor, 40_000, "{key:?} moves nothing the list would put back");
        folder.listed(&mut m, &mut w);
        folder.serve(&mut m, &mut w);
        assert_eq!((m.cursor, editing(&m)), (40_000, Some("jump")), "{key:?}");
    }
    named(&mut m, &mut w, "Down");
    assert_eq!(m.cursor, 99_998, "the list landed, so the next step moves");
    wire::finish(w, reader);
}

#[test]
fn a_list_that_fails_asks_again_so_the_jump_never_holds_the_keys() {
    let (mut w, reader) = wire::echo_wire();
    let folder = Folder::large();
    // A refresh the disk refused, and a folder on its way that went with its drive.
    for (to, line) in [
        ("/folder", r#"{"t":"error","where":"scan","path":"/folder","msg":"permission denied"}"#),
        ("/run/usb/a", r#"{"t":"gone","path":"/run/usb","parent":"/run"}"#),
    ] {
        let (mut m, answer) = asked(&folder, &mut w);
        named(&mut m, &mut w, "Return");
        m.open(PathBuf::from(to), &mut w).unwrap();
        m.receive(answer, &mut w).unwrap();
        drain(&mut w);
        reply(&mut m, &mut w, line);
        assert_eq!((m.pending.is_none(), m.path.to_str()), (true, Some("/folder")), "{line}");
        let sent = folder.serve(&mut m, &mut w);
        assert_eq!(commands(&sent).iter().filter(|c| **c == "fuzzyjump").count(), 1, "{line}");
        assert_eq!((m.cursor, m.fuzzy_jump.holds(), m.fuzzy_jump.waiting), (40_000, false, false), "{line}");
        // Nothing is left refused, so a later reply asks for nothing.
        reply(&mut m, &mut w, r#"{"t":"jobs","jobs":[]}"#);
        assert!(!commands(&drain(&mut w)).contains(&"fuzzyjump"), "{line}");
    }
    // A failed refresh under a jump that already landed gives n back too, and moves nothing itself.
    let mut m = stood(&folder, &mut w);
    m.cursor = 3;
    folder.listed(&mut m, &mut w);
    let answer = folder.answer(drain(&mut w).iter().rfind(|v| text(v, "c") == "fuzzyjump").unwrap());
    relist(&mut m, &mut w);
    m.receive(answer, &mut w).unwrap();
    reply(&mut m, &mut w, r#"{"t":"error","where":"scan","path":"/folder","msg":"permission denied"}"#);
    folder.serve(&mut m, &mut w);
    assert_eq!(m.cursor, 3);
    typed(&mut m, &mut w, "n");
    assert_eq!(m.cursor, 400);
    wire::finish(w, reader);
}

#[test]
fn an_answer_counts_only_in_the_listing_it_was_ranked_in() {
    let (mut w, reader) = wire::echo_wire();
    let folder = Folder::large();
    let mut m = folder.open(&mut w);
    reply(&mut m, &mut w, r#"{"t":"listed","n":100000,"listing":7}"#);
    typed(&mut m, &mut w, ";report");
    let line = fuzzyjump::answer(&folder.listing, "report", m.fuzzy_jump.id);
    let stamped = |listing: &str| line.replace(r#","ms":"#, &format!(r#"{listing},"ms":"#));
    for wrong in ["", r#","listing":6"#, r#","listing":8"#, r#","listing":-7"#, r#","listing":7.5"#, r#","listing":"7""#] {
        reply(&mut m, &mut w, &stamped(wrong));
        assert_eq!((m.cursor, m.fuzzy_jump.holds()), (0, true), "{wrong:?}");
    }
    reply(&mut m, &mut w, &stamped(r#","listing":7"#));
    assert_eq!((m.cursor, m.fuzzy_jump.holds()), (40_000, false));
    wire::finish(w, reader);
}

#[test]
fn a_malformed_row_or_place_is_dropped_and_never_read_as_row_zero() {
    let (mut w, reader) = wire::echo_wire();
    let folder = Folder::of(&["alpha", "beta", "gamma", "delta", "report"]);
    let mut m = folder.open(&mut w);
    typed(&mut m, &mut w, ";report");
    folder.serve(&mut m, &mut w);
    let bad = ["-1", "0.5", "-0.5", "NaN", "inf", "-inf", "1e300"];
    let mut answer = |rows: &[&str], best: &str| {
        ask(&mut m, &mut w).unwrap();
        m.fuzzy_jump.moves = true;
        m.cursor = 2;
        let number = |n: &str| Json::Num(n.into());
        let value = Json::Obj(vec![
            ("t".into(), word("fuzzyjumped")),
            ("id".into(), super::number(m.fuzzy_jump.id)),
            ("query".into(), word("report")),
            ("rows".into(), Json::Arr(rows.iter().map(|row| number(row)).collect())),
            ("best".into(), number(best)),
        ]);
        m.receive(value, &mut w).unwrap();
        assert!(!m.fuzzy_jump.waiting);
        (m.cursor, m.fuzzy_jump.rows.clone())
    };
    for bad in bad {
        assert_eq!(answer(&["1", "4"], bad), (2, vec![1, 4]), "best {bad}");
        assert_eq!(answer(&[bad, "1", "4"], "0"), (2, vec![1, 4]), "row {bad}");
        assert_eq!(answer(&[bad, "1", "4"], "2"), (4, vec![1, 4]), "best still counts places as sent past {bad}");
    }
    assert_eq!(answer(&["1", "4"], "2"), (2, vec![1, 4]), "best past the end");
    assert_eq!(answer(&["1", "5"], "1"), (2, vec![1]), "a row past the end");
    wire::finish(w, reader);
}

#[test]
fn closing_a_tab_ends_its_jump_when_the_next_tab_shows_the_same_folder() {
    let (mut w, reader) = wire::echo_wire();
    let folder = Folder::large();
    let mut m = folder.open(&mut w);
    typed(&mut m, &mut w, "t");
    folder.listed(&mut m, &mut w);
    folder.serve(&mut m, &mut w);
    assert_eq!((m.tabs.len(), m.tab), (2, 1));
    typed(&mut m, &mut w, ";report");
    folder.serve(&mut m, &mut w);
    named(&mut m, &mut w, "Return");
    assert!(standing(&m));
    typed(&mut m, &mut w, "w");
    folder.listed(&mut m, &mut w);
    let sent = folder.serve(&mut m, &mut w);
    assert_eq!((m.tabs.len(), m.path.to_str()), (1, Some("/folder")));
    assert!(!standing(&m) && m.fuzzy_jump.rows.is_empty(), "the closed tab took its jump along");
    assert!(!commands(&sent).contains(&"fuzzyjump"));
    typed(&mut m, &mut w, "N");
    assert_eq!(editing(&m), Some("mkdir"), "N is New folder in the tab that stays");
    wire::finish(w, reader);
}

#[test]
fn every_way_a_terminal_spells_shift_n_steps_back() {
    let (mut w, reader) = wire::echo_wire();
    let folder = Folder::large();
    // Plain bytes, then kitty's CSI u with no alternate, with the shifted letter, and with the text it typed.
    for bytes in [&b"N"[..], b"\x1b[110;2u", b"\x1b[110:78;2u", b"\x1b[110;2;78u"] {
        let keys = crate::tui::input::Decoder::default().feed(bytes, true);
        let mut m = stood(&folder, &mut w);
        keys.into_iter().for_each(|key| press(&mut m, &mut w, key));
        assert_eq!((m.cursor, editing(&m)), (400, None), "{bytes:?} steps from 40,000 back to 400");
    }
    for bytes in [&b"n"[..], b"\x1b[110u"] {
        let keys = crate::tui::input::Decoder::default().feed(bytes, true);
        let mut m = stood(&folder, &mut w);
        keys.into_iter().for_each(|key| press(&mut m, &mut w, key));
        assert_eq!(m.cursor, 99_998, "{bytes:?} steps on");
    }
    wire::finish(w, reader);
}
