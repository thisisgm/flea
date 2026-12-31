use super::{advance, clock, CLOCK};
use crate::jsondoc::{self, Json};
use crate::tui::{
    action_key_tests::{drain, listing},
    actions,
    input::Key,
    keymap::Map,
    model::{Model, Tab},
    relist::replay_keys,
    wire::{self, count, text, Wire},
};
use std::{path::PathBuf, time::Instant};

fn receive(model: &mut Model, wire: &mut Wire, line: &str) {
    model.receive(jsondoc::parse(line).unwrap(), wire).unwrap();
}

fn send(model: &mut Model, wire: &mut Wire, keys: impl IntoIterator<Item = Key>) {
    let map = Map::load();
    for key in keys {
        actions::key(model, &key, &map, wire).unwrap();
    }
}

fn answer_filter(model: &mut Model, wire: &mut Wire, query: &str, rows: &str) {
    let ask = drain(wire)
        .into_iter()
        .rev()
        .find(|line| text(line, "c") == "filter")
        .expect("filter request");
    receive(
        model,
        wire,
        &format!(
            r#"{{"t":"filtered","listing":{},"id":{},"query":"{query}","rows":{rows}}}"#,
            wire.listing.unwrap_or(1),
            count(&ask, "id")
        ),
    );
}

fn filtered_three(wire: &mut Wire, tab1_path: &str) -> Model {
    let mut m = Model::new(PathBuf::from("/w"), &Json::Null);
    m.open(PathBuf::from("/w"), wire).unwrap();
    receive(&mut m, wire, r#"{"t":"listed","path":"/w","listing":1,"n":3}"#);
    receive(
        &mut m,
        wire,
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"report-a.txt"},{"n":"other-1.txt"},{"n":"other-2.txt"}]}"#,
    );
    m.tabs.push(Tab {
        path: PathBuf::from(tab1_path),
        cursor: 0,
        back: Vec::new(),
        forward: Vec::new(),
    });
    drain(wire);
    send(&mut m, wire, "/rep".chars().map(|ch| Key::character(ch, "")));
    answer_filter(&mut m, wire, "rep", "[0]");
    send(&mut m, wire, [Key::named("Return", "")]);
    drain(wire);
    m
}

#[test]
fn loop4_r2_failed_tab_switch_and_close_preserve_filter_while_success_clears_it() {
    for action in ["tabNext", "tabClose"] {
        let (mut wire, reader) = wire::echo_wire();
        let mut m = filtered_three(&mut wire, "/locked");
        actions::act(&mut m, action, &mut wire).unwrap();
        drain(&mut wire);
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"error","where":"scan","path":"/locked","msg":"permission denied"}"#,
        );
        send(
            &mut m,
            &mut wire,
            [
                Key::named("Escape", ""),
                Key::character('A', "ctrl"),
                Key::character('d', ""),
                Key::character('d', ""),
            ],
        );
        assert_eq!(m.tab, 0, "{action} failure restores original tab");
        assert_eq!(m.filter, "rep", "{action} failure preserves filter");
        let trash = drain(&mut wire)
            .into_iter()
            .find(|line| text(line, "c") == "trash")
            .expect("trash request");
        assert_eq!(
            trash.get("rows"),
            Some(&jsondoc::parse("[0]").unwrap()),
            "{action} failure must never expand Select All to all 3 rows"
        );
        wire::finish(wire, reader);
    }

    // Successful tab switch and tab close onto a same-path tab must clear the filter cleanly.
    let (mut wire, reader) = wire::echo_wire();
    let mut m = filtered_three(&mut wire, "/w");
    actions::act(&mut m, "tabNext", &mut wire).unwrap();
    drain(&mut wire);
    receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":2,"n":3}"#);
    assert_eq!(m.tab, 1);
    assert!(m.filter.is_empty(), "same-path tab switch clears filter");
    let cmds = drain(&mut wire);
    assert!(cmds.iter().any(|line| text(line, "c") == "window"));
    assert!(cmds.iter().all(|line| text(line, "c") != "filter"));

    m.filter = "rep".into();
    actions::act(&mut m, "tabClose", &mut wire).unwrap();
    drain(&mut wire);
    receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":3,"n":3}"#);
    assert_eq!(m.tabs.len(), 1);
    assert!(m.filter.is_empty(), "same-path tab close clears filter");
    wire::finish(wire, reader);
}

#[test]
fn loop4_r2_tui_replay_does_not_trash_replacement_file_before_paint() {
    for filtered in [false, true] {
        let (mut wire, reader) = wire::echo_wire();
        let mut m = listing(&mut wire, "default");
        receive(&mut m, &mut wire, r#"{"t":"rows","start":0,"rows":[{"n":"item-a.txt"}]}"#);
        if filtered {
            send(&mut m, &mut wire, "/item".chars().map(|ch| Key::character(ch, "")));
            answer_filter(&mut m, &mut wire, "item", "[0]");
            send(&mut m, &mut wire, [Key::named("Return", "")]);
        }
        drain(&mut wire);
        m.refresh(&mut wire).unwrap();
        send(&mut m, &mut wire, [Key::character('d', ""), Key::character('d', "")]);
        drain(&mut wire);
        receive(&mut m, &mut wire, r#"{"t":"listed","path":"/listing","listing":2,"n":1}"#);
        if filtered {
            answer_filter(&mut m, &mut wire, "item", "[0]");
        }
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"item-b.txt"}]}"#,
        );
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"located","directory":"/listing","path":"/listing/item-a.txt","index":-1}"#,
        );
        drain(&mut wire);
        let _ = replay_keys(&mut m, &Map::load(), &mut wire).unwrap();
        assert!(m.key_arm.is_empty(), "filtered={filtered}: replacement file must not stay armed");
        assert!(
            drain(&mut wire).iter().all(|line| text(line, "c") != "trash"),
            "filtered={filtered}: replay must never trash replacement file item-b.txt"
        );
        wire::finish(wire, reader);
    }
}

#[test]
fn loop4_r2_tui_replay_honors_1500ms_sequence_expiry() {
    CLOCK.set(Some(Instant::now()));
    let (mut wire, reader) = wire::echo_wire();
    let mut m = listing(&mut wire, "default");
    (m.relist.clock, m.relist.origin) = (clock, clock());
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","start":0,"rows":[{"n":"alpha.txt","source":"1:10:32768"}]}"#,
    );
    drain(&mut wire);
    m.refresh(&mut wire).unwrap();
    send(&mut m, &mut wire, [Key::character('d', "")]);
    advance(1600);
    let second_at = clock();
    send(&mut m, &mut wire, [Key::character('d', "")]);
    drain(&mut wire);
    receive(&mut m, &mut wire, r#"{"t":"listed","path":"/listing","listing":2,"n":1}"#);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"alpha.txt","source":"1:10:32768"}]}"#,
    );
    drain(&mut wire);
    let _ = replay_keys(&mut m, &Map::load(), &mut wire).unwrap();
    assert_eq!(m.key_arm, "trashArm", "expired second d re-arms rather than trashing");
    assert_eq!(m.trash_armed_at, Some(second_at), "re-arm records the physical key timestamp");
    assert!(
        drain(&mut wire).iter().all(|line| text(line, "c") != "trash"),
        "queued d presses spaced > 1500 ms apart must expire without trashing"
    );
    wire::finish(wire, reader);
}

#[test]
fn loop4_r2_filtered_out_restore_path_drains_replay_and_owed_refresh() {
    for located_first in [true, false] {
        CLOCK.set(Some(Instant::now()));
        let (mut wire, reader) = wire::echo_wire();
        let mut m = Model::new(PathBuf::from("/w"), &Json::Null);
        (m.relist.clock, m.relist.origin) = (clock, clock());
        m.open(PathBuf::from("/w"), &mut wire).unwrap();
        receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":1,"n":100}"#);
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"report-a.txt"},{"n":"report-b.txt"}]}"#,
        );
        send(&mut m, &mut wire, "/rep".chars().map(|ch| Key::character(ch, "")));
        answer_filter(&mut m, &mut wire, "rep", "[0,1]");
        send(&mut m, &mut wire, [Key::named("Return", "")]);
        drain(&mut wire);

        // Rename match to a non-matching name sorting at index 50 (beyond initial window).
        receive(&mut m, &mut wire, r#"{"t":"renamed","ok":true,"path":"/w/zzz-nonmatch.txt"}"#);
        send(&mut m, &mut wire, [Key::named("Down", "")]);
        receive(&mut m, &mut wire, r#"{"t":"changed","path":"/w"}"#);
        drain(&mut wire);

        receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":2,"n":100}"#);
        let ask = drain(&mut wire)
            .into_iter()
            .rev()
            .find(|line| text(line, "c") == "filter")
            .unwrap();
        let filtered = format!(
            r#"{{"t":"filtered","listing":2,"id":{},"query":"rep","rows":[0,1]}}"#,
            count(&ask, "id")
        );
        let located = r#"{"t":"located","directory":"/w","path":"/w/zzz-nonmatch.txt","index":50}"#;
        if located_first {
            receive(&mut m, &mut wire, located);
            receive(&mut m, &mut wire, &filtered);
        } else {
            receive(&mut m, &mut wire, &filtered);
            receive(&mut m, &mut wire, located);
        }
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"report-b.txt"},{"n":"report-c.txt"}]}"#,
        );
        drain(&mut wire);

        assert!(m.restore_path.is_none(), "located_first={located_first}");
        assert!(replay_keys(&mut m, &Map::load(), &mut wire).unwrap());
        assert_eq!(m.cursor, 1, "located_first={located_first}: Down replays");
        drain(&mut wire);
        advance(5000);
        m.relist_due(&mut wire).unwrap();
        assert!(
            drain(&mut wire).iter().any(|line| text(line, "c") == "list"),
            "located_first={located_first}: owed refresh delivers after queue drains"
        );
        wire::finish(wire, reader);
    }
}

#[test]
fn loop4_r2_tui_queued_new_folder_editor_and_overflow_recovery() {
    // 1. Pending refresh + N then q opens new-folder editor with "q" and does not quit.
    for mods in ["", "shift"] {
        let (mut wire, reader) = wire::echo_wire();
        let mut m = listing(&mut wire, "default");
        m.refresh(&mut wire).unwrap();
        send(&mut m, &mut wire, [Key::character('N', mods), Key::character('q', "")]);
        assert!(!m.quit, "mods={mods}: N then q must not quit while pending");
        receive(&mut m, &mut wire, r#"{"t":"listed","path":"/listing","listing":2,"n":2}"#);
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"folder","d":true},{"n":"file"}]}"#,
        );
        assert!(replay_keys(&mut m, &Map::load(), &mut wire).unwrap());
        assert!(!m.quit);
        let editor = m.editor.as_ref().expect("mkdir editor opens on replay");
        assert_eq!((editor.kind, editor.value.as_str()), ("mkdir", "q"));
        wire::finish(wire, reader);
    }

    // 2. Pending refresh + N, Escape, q cancels the queued editor and quits cleanly.
    let (mut wire, reader) = wire::echo_wire();
    let mut m = listing(&mut wire, "default");
    m.refresh(&mut wire).unwrap();
    send(
        &mut m,
        &mut wire,
        [Key::character('N', "shift"), Key::named("Escape", ""), Key::character('q', "")],
    );
    assert!(m.quit, "N, Escape, q must quit cleanly");
    wire::finish(wire, reader);

    // 3. Pending refresh + 65 keys overflows cleanly without executing a truncated command.
    let (mut wire, reader) = wire::echo_wire();
    let mut m = listing(&mut wire, "default");
    m.refresh(&mut wire).unwrap();
    send(&mut m, &mut wire, std::iter::repeat_n(Key::named("Down", ""), 65));
    assert!(!m.message.is_empty(), "overflow reports a status message");
    receive(&mut m, &mut wire, r#"{"t":"listed","path":"/listing","listing":2,"n":2}"#);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"folder","d":true},{"n":"file"}]}"#,
    );
    assert!(!replay_keys(&mut m, &Map::load(), &mut wire).unwrap());
    assert_eq!(m.cursor, 0);
    wire::finish(wire, reader);
}

#[test]
fn loop4_r2_tui_replay_catches_recoverable_f2_enoent_and_drops_trailing_keys() {
    let (mut wire, reader) = wire::echo_wire();
    let mut m = Model::new(PathBuf::from("/nonexistent-flea-r2-dir"), &Json::Null);
    m.open(PathBuf::from("/nonexistent-flea-r2-dir"), &mut wire).unwrap();
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"listed","path":"/nonexistent-flea-r2-dir","listing":1,"n":2}"#,
    );
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"gone.txt","source":"1:10:32768"},{"n":"keep.txt","source":"1:11:32768"}]}"#,
    );
    drain(&mut wire);
    m.refresh(&mut wire).unwrap();
    send(
        &mut m,
        &mut wire,
        [Key::named("F2", ""), Key::named("Down", ""), Key::character('d', ""), Key::character('d', "")],
    );
    drain(&mut wire);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"listed","path":"/nonexistent-flea-r2-dir","listing":2,"n":2}"#,
    );
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"gone.txt","source":"1:10:32768"},{"n":"keep.txt","source":"1:11:32768"}]}"#,
    );
    drain(&mut wire);
    let result = replay_keys(&mut m, &Map::load(), &mut wire);
    assert!(result.is_ok(), "ENOENT must not terminate session: {result:?}");
    assert!(!m.quit);
    assert!(!m.error.is_empty(), "ENOENT surfaced via fail_io");
    assert!(m.editor.is_none());
    assert_eq!(m.cursor, 0, "trailing keys must not execute as listing commands");
    assert!(drain(&mut wire).iter().all(|line| text(line, "c") != "trash"));
    wire::finish(wire, reader);
}
