use super::{
    advance, clock,
    r6::{draw_frame, receive, send},
    CLOCK,
};
use crate::jsondoc::{self, Json};
use crate::tui::{
    action_key_tests::{drain, listing},
    hold::Hold,
    input::Key,
    keymap::Map,
    model::Model,
    relist::replay_keys,
    render::{self, Screen},
    wire::{self, count, text},
};
use std::{path::PathBuf, time::Instant};

#[test]
fn loop4_r6_tui_small_window_notice_never_certifies_unseen_replacement() {
    CLOCK.set(Some(Instant::now()));

    let (mut wire, reader) = wire::echo_wire();
    let mut m = Model::new(PathBuf::from("/w"), &Json::Null);
    (m.relist.clock, m.relist.origin) = (clock, clock());
    m.track_paint();
    m.resize_body(render::body_height(24));
    m.columns = 80;
    let mut hold = Hold::new();
    let mut screen = Screen::new();
    let started = clock();

    // Paint A at 80x24.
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
    let normal = draw_frame(&mut screen, &m, 80, 24);
    assert!(normal.contains("a.txt"), "initial 80x24 frame must show A");
    m.note_painted_surface(screen.drawn_surface());
    drain(&mut wire);

    // Resize to 80x4, land B on listing 2, settle peek and missing A anchor.
    m.resize_body(render::body_height(4));
    m.columns = 80;
    m.refresh(&mut wire).unwrap();
    hold.sync(&m, clock());
    drain(&mut wire);

    receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":2,"n":1}"#);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"b.txt","source":"1:20:32768"}]}"#,
    );
    receive(&mut m, &mut wire, r#"{"t":"peeked","path":"/","rows":[{"n":"w","d":true}]}"#);
    receive(&mut m, &mut wire, r#"{"t":"located","directory":"/w","path":"/w/a.txt","index":-1}"#);
    hold.sync(&m, clock());
    m.held = hold.hold(&m, clock(), started);
    assert!(!m.held);
    let small = draw_frame(&mut screen, &m, 80, 4);
    assert!(!small.contains("b.txt"), "80x4 resize notice must not draw B");
    m.note_painted_surface(screen.drawn_surface());
    drain(&mut wire);

    // Direct dd must be refused while at 80x4 (no file row drawn).
    send(&mut m, &mut wire, [Key::character('d', ""), Key::character('d', "")]);
    assert!(m.key_arm.is_empty(), "direct d must not arm while at 80x4 resize notice");
    assert!(
        drain(&mut wire).iter().all(|line| text(line, "c") != "trash"),
        "direct dd while at 80x4 resize notice must not trash B"
    );

    // Start listing 3, press d while pending, deliver same B and settle.
    m.refresh(&mut wire).unwrap();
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
    receive(&mut m, &mut wire, r#"{"t":"located","directory":"/w","path":"/w/b.txt","index":0}"#);
    hold.sync(&m, clock());
    m.held = hold.hold(&m, clock(), started);
    assert!(!m.held);
    let _ = replay_keys(&mut m, &Map::load(), &mut wire).unwrap();
    assert!(
        m.key_arm.is_empty(),
        "80x4 resize notice must never certify unseen B for queued d replay"
    );
    drain(&mut wire);

    advance(200);
    send(&mut m, &mut wire, [Key::character('d', "")]);
    assert!(m.key_arm.is_empty(), "direct second d while still at 80x4 must not arm");
    assert!(
        drain(&mut wire).iter().all(|line| text(line, "c") != "trash"),
        "direct second d after 80x4 notice must not trash unseen B"
    );

    // Resize back to 80x24, paint B, and verify fresh dd succeeds.
    m.resize_body(render::body_height(24));
    m.columns = 80;
    let restored = draw_frame(&mut screen, &m, 80, 24);
    assert!(restored.contains("b.txt"), "restored 80x24 frame must draw B");
    m.note_painted_surface(screen.drawn_surface());
    drain(&mut wire);

    send(&mut m, &mut wire, [Key::character('d', ""), Key::character('d', "")]);
    let trash = drain(&mut wire)
        .into_iter()
        .find(|line| text(line, "c") == "trash")
        .expect("fresh dd after resizing back to 80x24 and drawing B must trash");
    assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[0]").unwrap()));
    wire::finish(wire, reader);
}

#[test]
fn loop4_r6_tui_escape_cancels_awaiting_jump_before_queued_editor() {
    for opener in ['/', ';'] {
        let (mut wire, reader) = wire::echo_wire();
        let mut m = listing(&mut wire, "default");
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"rows","start":0,"rows":[{"n":"alpha-1.txt"},{"n":"b.txt"},{"n":"alpha-2.txt"}]}"#,
        );
        assert_eq!(m.cursor, 0);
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
        assert!(m.fuzzy_jump.holds(), "opener={opener}: live Jump must hold awaiting reply");
        assert!(m.editor.is_none(), "opener={opener}: no live editor while awaiting reply");

        receive(&mut m, &mut wire, r#"{"t":"changed","path":"/listing"}"#);
        assert!(
            drain(&mut wire).iter().all(|line| text(line, "c") != "list"),
            "opener={opener}: owed refresh stays deferred while Jump suffix is queued"
        );

        send(&mut m, &mut wire, [Key::named("Escape", "")]);
        assert!(
            !m.fuzzy_jump.holds(),
            "opener={opener}: Escape must immediately release awaiting Jump wait"
        );
        assert!(m.editor.is_none(), "opener={opener}: Escape must not open any editor");
        drain(&mut wire);

        receive(
            &mut m,
            &mut wire,
            &format!(
                r#"{{"t":"fuzzyjumped","id":{},"query":"a","n":3,"rows":[0,2],"best":1,"listing":2}}"#,
                count(&ask, "id")
            ),
        );
        assert_eq!(
            m.cursor, 0,
            "opener={opener}: late matching reply after Escape must leave cursor at 0"
        );
        assert!(
            !replay_keys(&mut m, &Map::load(), &mut wire).unwrap(),
            "opener={opener}: queued suffix must have been discarded by Escape"
        );
        assert!(
            m.editor.is_none(),
            "opener={opener}: neither Filter nor Jump editor may open after Escape"
        );
        drain(&mut wire);

        m.relist_due(&mut wire).unwrap();
        assert!(
            drain(&mut wire).iter().any(|line| text(line, "c") == "list"),
            "opener={opener}: owed refresh must drain after Escape clears queued suffix"
        );
        wire::finish(wire, reader);
    }
}
