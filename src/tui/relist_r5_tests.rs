use super::{advance, clock, fixture::OwnedFixture, CLOCK};
use crate::jsondoc::{self, Json};
use crate::tui::{
    action_key_tests::{drain, listing},
    actions,
    hold::Hold,
    input::Key,
    keymap::Map,
    model::Model,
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

#[test]
fn loop4_r5_tui_replay_refuses_sourceless_rows_across_refresh_for_dd_and_rename() {
    CLOCK.set(Some(Instant::now()));

    // 1. Source-less a.txt across a refresh: queued single d must never arm or trash.
    let (mut wire, reader) = wire::echo_wire();
    let mut m = Model::new(PathBuf::from("/w"), &Json::Null);
    (m.relist.clock, m.relist.origin) = (clock, clock());
    let mut hold = Hold::new();
    let started = clock();
    m.open(PathBuf::from("/w"), &mut wire).unwrap();
    receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":1,"n":1}"#);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"a.txt","d":false,"s":42,"p":33188,"m":1700000000}]}"#,
    );
    receive(&mut m, &mut wire, r#"{"t":"peeked","path":"/","rows":[{"n":"w","d":true}]}"#);
    hold.sync(&m, clock());
    hold.mark_painted();
    m.held = hold.hold(&m, clock(), started);
    assert!(!m.held);
    drain(&mut wire);

    m.refresh(&mut wire).unwrap();
    hold.sync(&m, clock());
    send(&mut m, &mut wire, [Key::character('d', "")]);
    drain(&mut wire);

    receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":2,"n":1}"#);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"a.txt","d":false,"s":42,"p":33188,"m":1700000000}]}"#,
    );
    receive(&mut m, &mut wire, r#"{"t":"peeked","path":"/","rows":[{"n":"w","d":true}]}"#);
    hold.sync(&m, clock());
    m.held = hold.hold(&m, clock(), started);
    assert!(!m.held);
    let _ = replay_keys(&mut m, &Map::load(), &mut wire).unwrap();
    assert!(
        m.key_arm.is_empty(),
        "replay must not arm when both sides lack concrete source across refresh"
    );
    drain(&mut wire);

    advance(200);
    send(&mut m, &mut wire, [Key::character('d', "")]);
    assert!(
        drain(&mut wire).iter().all(|line| text(line, "c") != "trash"),
        "direct second d after unproven replay must not trash"
    );

    // Control: fresh settled dd on a source-less row still works.
    send(&mut m, &mut wire, [Key::named("Escape", "")]);
    drain(&mut wire);
    send(&mut m, &mut wire, [Key::character('d', ""), Key::character('d', "")]);
    let trash = drain(&mut wire)
        .into_iter()
        .find(|line| text(line, "c") == "trash")
        .expect("fresh settled dd on source-less row still trashes");
    assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[0]").unwrap()));
    wire::finish(wire, reader);

    // 2. Source-less a.txt across a refresh: queued F2 must never open rename.
    let fixture = OwnedFixture::new("r5-sourceless-f2");
    let dir = fixture.root().to_path_buf();
    let _a = fixture.write_file("a.txt", b"a");
    let dir_s = dir.to_string_lossy().into_owned();
    let parent_s = dir.parent().unwrap().to_string_lossy().into_owned();

    let (mut wire, reader) = wire::echo_wire();
    let mut m = Model::new(dir.clone(), &Json::Null);
    (m.relist.clock, m.relist.origin) = (clock, clock());
    let mut hold = Hold::new();
    let started = clock();
    m.open(dir.clone(), &mut wire).unwrap();
    receive(&mut m, &mut wire, &format!(r#"{{"t":"listed","path":"{dir_s}","listing":1,"n":1}}"#));
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"a.txt","d":false,"s":1,"p":33188,"m":1700000000}]}"#,
    );
    receive(&mut m, &mut wire, &format!(r#"{{"t":"peeked","path":"{parent_s}","rows":[]}}"#));
    hold.sync(&m, clock());
    hold.mark_painted();
    m.held = hold.hold(&m, clock(), started);
    drain(&mut wire);

    m.refresh(&mut wire).unwrap();
    send(&mut m, &mut wire, [Key::named("F2", "")]);
    drain(&mut wire);
    receive(&mut m, &mut wire, &format!(r#"{{"t":"listed","path":"{dir_s}","listing":2,"n":1}}"#));
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"a.txt","d":false,"s":1,"p":33188,"m":1700000000}]}"#,
    );
    receive(&mut m, &mut wire, &format!(r#"{{"t":"peeked","path":"{parent_s}","rows":[]}}"#));
    hold.sync(&m, clock());
    m.held = hold.hold(&m, clock(), started);
    let _ = replay_keys(&mut m, &Map::load(), &mut wire).unwrap();
    assert!(
        m.editor.is_none(),
        "queued F2 must refuse source-less equal-metadata row across refresh"
    );
    wire::finish(wire, reader);
}

#[test]
fn loop4_r5_tui_back_to_back_held_refresh_never_promotes_unpainted_row() {
    CLOCK.set(Some(Instant::now()));

    // 1. Held on painted A while listing 2 holds B; changed starts listing 3; d must never arm B.
    let (mut wire, reader) = wire::echo_wire();
    let mut m = Model::new(PathBuf::from("/w"), &Json::Null);
    (m.relist.clock, m.relist.origin) = (clock, clock());
    let mut hold = Hold::new();
    let started = clock();
    m.open(PathBuf::from("/w"), &mut wire).unwrap();
    receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":1,"n":1}"#);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"a.txt","source":"1:10:32768"}]}"#,
    );
    receive(&mut m, &mut wire, r#"{"t":"peeked","path":"/","rows":[{"n":"w","d":true}]}"#);
    hold.sync(&m, clock());
    hold.mark_painted();
    m.held = hold.hold(&m, clock(), started);
    assert!(!m.held);
    drain(&mut wire);

    m.refresh(&mut wire).unwrap();
    hold.sync(&m, clock());
    receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":2,"n":1}"#);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"b.txt","source":"1:20:32768"}]}"#,
    );
    hold.sync(&m, clock());
    m.held = hold.hold(&m, clock(), started);
    assert!(m.held, "listing 2 must stay held while peeked is delayed");
    drain(&mut wire);

    receive(&mut m, &mut wire, r#"{"t":"changed","path":"/w"}"#);
    assert!(
        drain(&mut wire).iter().any(|line| text(line, "c") == "list"),
        "changed with no pacing debt sends listing 3 while peek is delayed"
    );
    hold.sync(&m, clock());
    send(&mut m, &mut wire, [Key::character('d', "")]);
    drain(&mut wire);

    receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":3,"n":1}"#);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":3,"start":0,"rows":[{"n":"b.txt","source":"1:20:32768"}]}"#,
    );
    receive(&mut m, &mut wire, r#"{"t":"peeked","path":"/","rows":[{"n":"w","d":true}]}"#);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"located","directory":"/w","path":"/w/b.txt","index":0}"#,
    );
    hold.sync(&m, clock());
    m.held = hold.hold(&m, clock(), started);
    assert!(!m.held);
    let _ = replay_keys(&mut m, &Map::load(), &mut wire).unwrap();
    assert!(
        m.key_arm.is_empty(),
        "back-to-back held refresh must not promote unpainted B into before_target"
    );
    drain(&mut wire);

    advance(200);
    send(&mut m, &mut wire, [Key::character('d', "")]);
    assert!(
        drain(&mut wire).iter().all(|line| text(line, "c") != "trash"),
        "direct second d after back-to-back held refresh must not trash B"
    );
    wire::finish(wire, reader);

    // 2. Same back-to-back held refresh with F2: rename editor must never open on B.
    let fixture = OwnedFixture::new("r5-held-b2b-f2");
    let dir = fixture.root().to_path_buf();
    let _a = fixture.write_file("a.txt", b"a");
    let b = fixture.write_file("b.txt", b"b");
    let dir_s = dir.to_string_lossy().into_owned();
    let b_s = b.to_string_lossy().into_owned();
    let parent_s = dir.parent().unwrap().to_string_lossy().into_owned();

    let (mut wire, reader) = wire::echo_wire();
    let mut m = Model::new(dir.clone(), &Json::Null);
    (m.relist.clock, m.relist.origin) = (clock, clock());
    let mut hold = Hold::new();
    let started = clock();
    m.open(dir.clone(), &mut wire).unwrap();
    receive(&mut m, &mut wire, &format!(r#"{{"t":"listed","path":"{dir_s}","listing":1,"n":1}}"#));
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"a.txt","source":"1:10:32768"}]}"#,
    );
    receive(&mut m, &mut wire, &format!(r#"{{"t":"peeked","path":"{parent_s}","rows":[]}}"#));
    hold.sync(&m, clock());
    hold.mark_painted();
    m.held = hold.hold(&m, clock(), started);
    drain(&mut wire);

    m.refresh(&mut wire).unwrap();
    hold.sync(&m, clock());
    receive(&mut m, &mut wire, &format!(r#"{{"t":"listed","path":"{dir_s}","listing":2,"n":1}}"#));
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"b.txt","source":"1:20:32768"}]}"#,
    );
    hold.sync(&m, clock());
    m.held = hold.hold(&m, clock(), started);
    assert!(m.held);
    drain(&mut wire);

    receive(&mut m, &mut wire, &format!(r#"{{"t":"changed","path":"{dir_s}"}}"#));
    assert!(drain(&mut wire).iter().any(|line| text(line, "c") == "list"));
    hold.sync(&m, clock());
    send(&mut m, &mut wire, [Key::named("F2", "")]);
    drain(&mut wire);

    receive(&mut m, &mut wire, &format!(r#"{{"t":"listed","path":"{dir_s}","listing":3,"n":1}}"#));
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":3,"start":0,"rows":[{"n":"b.txt","source":"1:20:32768"}]}"#,
    );
    receive(&mut m, &mut wire, &format!(r#"{{"t":"peeked","path":"{parent_s}","rows":[]}}"#));
    receive(
        &mut m,
        &mut wire,
        &format!(r#"{{"t":"located","directory":"{dir_s}","path":"{b_s}","index":0}}"#),
    );
    hold.sync(&m, clock());
    m.held = hold.hold(&m, clock(), started);
    assert!(!m.held);
    let _ = replay_keys(&mut m, &Map::load(), &mut wire).unwrap();
    assert!(
        m.editor.is_none(),
        "back-to-back held refresh must never open rename on unpainted B"
    );
    wire::finish(wire, reader);
}

#[test]
fn loop4_r5_tui_queued_editor_after_jump_preserves_text_before_fuzzyjumped() {
    for (opener, kind, expected) in [('/', "filter", "q"), (';', "jump", "aq")] {
        let (mut wire, reader) = wire::echo_wire();
        let mut m = listing(&mut wire, "default");
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"rows","start":0,"rows":[{"n":"alpha-1.txt"},{"n":"b.txt"},{"n":"alpha-2.txt"}]}"#,
        );
        drain(&mut wire);

        m.refresh(&mut wire).unwrap();
        send(
            &mut m,
            &mut wire,
            [
                Key::character(';', ""),
                Key::character('a', ""),
                Key::named("Return", ""),
                Key::character('N', "shift"),
                Key::character('n', ""),
                Key::character(opener, ""),
            ],
        );
        drain(&mut wire);

        receive(&mut m, &mut wire, r#"{"t":"listed","path":"/listing","listing":2,"n":3}"#);
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"alpha-1.txt"},{"n":"b.txt"},{"n":"alpha-2.txt"}]}"#,
        );
        drain(&mut wire);

        assert!(replay_keys(&mut m, &Map::load(), &mut wire).unwrap());
        let ask = drain(&mut wire)
            .into_iter()
            .rev()
            .find(|line| text(line, "c") == "fuzzyjump")
            .expect("queued jump query sent");

        // Type q before fuzzyjumped arrives: must feed the queued editor rather than Quit.
        send(&mut m, &mut wire, [Key::character('q', "")]);
        assert!(!m.quit, "opener={opener}: q before fuzzyjumped must not quit");
        drain(&mut wire);

        receive(
            &mut m,
            &mut wire,
            &format!(
                r#"{{"t":"fuzzyjumped","id":{},"query":"a","n":3,"rows":[0,2],"best":0,"listing":2}}"#,
                count(&ask, "id")
            ),
        );
        drain(&mut wire);

        assert!(replay_keys(&mut m, &Map::load(), &mut wire).unwrap());
        assert!(!m.quit, "opener={opener}: replay must not quit");
        let windows = drain(&mut wire)
            .into_iter()
            .filter(|line| text(line, "c") == "window")
            .count();
        assert_eq!(windows, 2, "opener={opener}: both Jump steps N and n must apply");
        assert_eq!(m.cursor, 0, "opener={opener}: N wraps to 2 and n returns to 0");
        let editor = m
            .editor
            .as_ref()
            .expect("queued editor after Jump must open on matching reply");
        assert_eq!(
            (editor.kind, editor.value.as_str()),
            (kind, expected),
            "opener={opener}: queued editor must receive q"
        );
        wire::finish(wire, reader);
    }

    // Control: explicit Escape while awaiting fuzzyjumped cancels the queued suffix.
    let (mut wire, reader) = wire::echo_wire();
    let mut m = listing(&mut wire, "default");
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","start":0,"rows":[{"n":"alpha-1.txt"},{"n":"b.txt"},{"n":"alpha-2.txt"}]}"#,
    );
    drain(&mut wire);
    m.refresh(&mut wire).unwrap();
    send(
        &mut m,
        &mut wire,
        [
            Key::character(';', ""),
            Key::character('a', ""),
            Key::named("Return", ""),
            Key::character('N', "shift"),
            Key::character('n', ""),
        ],
    );
    drain(&mut wire);
    receive(&mut m, &mut wire, r#"{"t":"listed","path":"/listing","listing":2,"n":3}"#);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"alpha-1.txt"},{"n":"b.txt"},{"n":"alpha-2.txt"}]}"#,
    );
    drain(&mut wire);
    assert!(replay_keys(&mut m, &Map::load(), &mut wire).unwrap());
    drain(&mut wire);
    send(&mut m, &mut wire, [Key::named("Escape", ""), Key::character('q', "")]);
    assert!(m.quit, "explicit Escape while awaiting fuzzyjumped cancels Jump and allows quit");
    wire::finish(wire, reader);
}
