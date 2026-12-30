use super::{
    advance, clock,
    r6::{draw_frame, receive, send},
    CLOCK,
};
use crate::jsondoc::{self, Json};
use crate::tui::{
    action_key_tests::{drain, listing},
    input::Key,
    keymap::Map,
    model::Model,
    relist::replay_keys,
    render::{self, Screen},
    wire::{self, count, text},
};
use std::{path::PathBuf, time::Instant};

fn setup_three_files(columns: usize, lines: usize) -> (Model, wire::Wire, std::thread::JoinHandle<()>, Screen) {
    let (mut wire, reader) = wire::echo_wire();
    let mut m = Model::new(PathBuf::from("/w"), &Json::Null);
    (m.relist.clock, m.relist.origin) = (clock, clock());
    m.track_paint();
    m.preview_visible = false;
    m.resize_body(render::body_height(lines));
    m.columns = columns;
    m.open(PathBuf::from("/w"), &mut wire).unwrap();
    receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":1,"n":3}"#);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"alpha.txt","source":"1:10:32768"},{"n":"beta.txt","source":"1:20:32768"},{"n":"gamma.txt","source":"1:30:32768"}]}"#,
    );
    receive(&mut m, &mut wire, r#"{"t":"peeked","path":"/","rows":[{"n":"w","d":true}]}"#);
    drain(&mut wire);
    (m, wire, reader, Screen::new())
}

#[test]
fn loop4_r7_tui_hidden_mark_and_same_batch_move_never_trash() {
    CLOCK.set(Some(Instant::now()));

    // 1. Never-shown offscreen mark at 80x7 with a 2-line error leaving only alpha.txt visible.
    {
        let (mut m, mut wire, reader, mut screen) = setup_three_files(80, 7);
        m.fail("Preview failed\nDetails on second line".into());
        assert_eq!(m.error_rows(78, render::body_height(7)).len(), 2);

        let frame_a = draw_frame(&mut screen, &m, 80, 7);
        assert!(frame_a.contains("alpha.txt"), "A must appear on the single uncovered row");
        assert!(!frame_a.contains("beta.txt"), "B must be covered by the 2-line error");
        m.note_painted_surface(screen.drawn_surface());

        // Move Down to B, settle window, and redraw: B is still hidden behind the error.
        send(&mut m, &mut wire, [Key::named("Down", "")]);
        drain(&mut wire);
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"alpha.txt","source":"1:10:32768"},{"n":"beta.txt","source":"1:20:32768"},{"n":"gamma.txt","source":"1:30:32768"}]}"#,
        );
        assert_eq!(m.cursor, 1);
        let frame_b = draw_frame(&mut screen, &m, 80, 7);
        assert!(!frame_b.contains("beta.txt"), "B remains hidden after moving Down");
        m.note_painted_surface(screen.drawn_surface());

        // Mark hidden B with v and redraw: alpha.txt is unrelated and must not authorize B.
        send(&mut m, &mut wire, [Key::character('v', "")]);
        assert!(m.selected.contains(&1), "toggleSelect marks loaded B");
        let _ = draw_frame(&mut screen, &m, 80, 7);
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        // Press dd within 1500 ms: zero Trash allowed for never-shown offscreen mark B.
        send(&mut m, &mut wire, [Key::character('d', "")]);
        advance(200);
        send(&mut m, &mut wire, [Key::character('d', "")]);
        assert!(
            drain(&mut wire).iter().all(|line| text(line, "c") != "trash"),
            "unrelated visible row A must never authorize Trash for hidden marked B"
        );

        // Once B becomes visible (resize to 80x24 and draw), fresh dd trashes marked B.
        m.resize_body(render::body_height(24));
        m.columns = 80;
        let visible = draw_frame(&mut screen, &m, 80, 24);
        assert!(visible.contains("beta.txt"), "B is now visible at 80x24");
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        send(&mut m, &mut wire, [Key::character('d', "")]);
        advance(200);
        send(&mut m, &mut wire, [Key::character('d', "")]);
        let trash = drain(&mut wire)
            .into_iter()
            .find(|line| text(line, "c") == "trash")
            .expect("fresh dd after B becomes visible must trash B");
        assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[1]").unwrap()));
        wire::finish(wire, reader);
    }

    // 2. Same-batch Down, d, d from painted A without redrawing must never trash unpainted B.
    {
        let (mut m, mut wire, reader, mut screen) = setup_three_files(80, 24);
        let frame_a = draw_frame(&mut screen, &m, 80, 24);
        assert!(frame_a.contains("alpha.txt"));
        m.note_painted_surface(screen.drawn_surface());

        send(
            &mut m,
            &mut wire,
            [
                Key::named("Down", ""),
                Key::character('d', ""),
                Key::character('d', ""),
            ],
        );
        assert_eq!(m.cursor, 1);
        assert!(m.key_arm.is_empty(), "Down,d,d in one batch must not arm unpainted B");
        assert!(
            drain(&mut wire).iter().all(|line| text(line, "c") != "trash"),
            "Down,d,d in one batch must send zero Trash"
        );

        // After redraw paints B as cursor, fresh dd trashes B.
        let _ = draw_frame(&mut screen, &m, 80, 24);
        m.note_painted_surface(screen.drawn_surface());
        send(&mut m, &mut wire, [Key::character('d', ""), Key::character('d', "")]);
        let trash = drain(&mut wire)
            .into_iter()
            .find(|line| text(line, "c") == "trash")
            .expect("fresh dd after B paints as cursor must trash B");
        assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[1]").unwrap()));
        wire::finish(wire, reader);
    }

    // 3. Controls: visible mark trashes immediately, and intentional multi-selection survives scrolling.
    {
        let (mut wire, reader) = wire::echo_wire();
        let mut m = Model::new(PathBuf::from("/w"), &Json::Null);
        (m.relist.clock, m.relist.origin) = (clock, clock());
        m.track_paint();
        m.preview_visible = false;
        m.resize_body(render::body_height(8));
        m.columns = 80;
        let mut screen = Screen::new();
        m.open(PathBuf::from("/w"), &mut wire).unwrap();
        receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":1,"n":8}"#);
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"f0.txt","source":"1:0:32768"},{"n":"f1.txt","source":"1:1:32768"},{"n":"f2.txt","source":"1:2:32768"},{"n":"f3.txt","source":"1:3:32768"}]}"#,
        );
        receive(&mut m, &mut wire, r#"{"t":"peeked","path":"/","rows":[{"n":"w","d":true}]}"#);
        drain(&mut wire);

        // Paint f0..f3, mark visible f0, redraw, and verify dd trashes [0].
        let _ = draw_frame(&mut screen, &m, 80, 8);
        m.note_painted_surface(screen.drawn_surface());
        send(&mut m, &mut wire, [Key::character('v', "")]);
        let _ = draw_frame(&mut screen, &m, 80, 8);
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);
        send(&mut m, &mut wire, [Key::character('d', ""), Key::character('d', "")]);
        let trash = drain(&mut wire)
            .into_iter()
            .find(|line| text(line, "c") == "trash")
            .expect("visible mark f0 must trash");
        assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[0]").unwrap()));

        // Also mark visible f1, then scroll down to f6 so marks {0, 1} are offscreen; dd must still trash [0, 1].
        send(&mut m, &mut wire, [Key::named("Down", "")]);
        drain(&mut wire);
        let _ = draw_frame(&mut screen, &m, 80, 8);
        m.note_painted_surface(screen.drawn_surface());
        send(&mut m, &mut wire, [Key::character('v', "")]);
        let _ = draw_frame(&mut screen, &m, 80, 8);
        m.note_painted_surface(screen.drawn_surface());

        for _ in 0..5 {
            send(&mut m, &mut wire, [Key::named("Down", "")]);
        }
        drain(&mut wire);
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"rows","listing":1,"start":3,"rows":[{"n":"f3.txt","source":"1:3:32768"},{"n":"f4.txt","source":"1:4:32768"},{"n":"f5.txt","source":"1:5:32768"},{"n":"f6.txt","source":"1:6:32768"}]}"#,
        );
        assert_eq!(m.cursor, 6);
        let scrolled = draw_frame(&mut screen, &m, 80, 8);
        assert!(scrolled.contains("f6.txt") && !scrolled.contains("f0.txt"));
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        send(&mut m, &mut wire, [Key::character('d', ""), Key::character('d', "")]);
        let trash = drain(&mut wire)
            .into_iter()
            .find(|line| text(line, "c") == "trash")
            .expect("intentional multi-selection must survive scrolling offscreen");
        assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[0,1]").unwrap()));
        wire::finish(wire, reader);
    }
}

#[test]
fn loop4_r7_tui_escape_cancels_awaiting_jump_even_with_footer_error() {
    for opener in ['/', ';'] {
        for with_changed in [false, true] {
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
            assert!(m.fuzzy_jump.holds());
            assert!(m.editor.is_none());

            if with_changed {
                receive(&mut m, &mut wire, r#"{"t":"changed","path":"/listing"}"#);
                assert!(drain(&mut wire).iter().all(|line| text(line, "c") != "list"));
            }

            // Set an unrelated nonmodal footer error before Escape.
            m.fail("Preview failed".into());

            send(&mut m, &mut wire, [Key::named("Escape", "")]);
            assert!(
                !m.fuzzy_jump.holds(),
                "opener={opener}, changed={with_changed}: Escape must cancel awaiting Jump even with footer error"
            );
            assert_eq!(
                m.error, "Preview failed",
                "opener={opener}, changed={with_changed}: Escape owned by Jump must leave unrelated footer error for its own dismissal"
            );
            assert!(m.editor.is_none());
            drain(&mut wire);

            // Late matching reply must NOT move cursor from 0 to 2.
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
                "opener={opener}, changed={with_changed}: late fuzzyjumped must not move cursor"
            );
            assert!(
                !replay_keys(&mut m, &Map::load(), &mut wire).unwrap(),
                "opener={opener}, changed={with_changed}: queued suffix must stay discarded"
            );
            assert!(m.editor.is_none());

            // Next Escape dismisses the unrelated footer error cleanly.
            send(&mut m, &mut wire, [Key::named("Escape", "")]);
            assert!(m.error.is_empty(), "second Escape dismisses footer error");

            if with_changed {
                m.relist_due(&mut wire).unwrap();
                assert!(
                    drain(&mut wire).iter().any(|line| text(line, "c") == "list"),
                    "opener={opener}: owed refresh still drains"
                );
            }
            wire::finish(wire, reader);
        }
    }

    // Live-editor control: a live Jump editor keeps Escape even with a footer error present.
    let (mut wire, reader) = wire::echo_wire();
    let mut m = listing(&mut wire, "default");
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","start":0,"rows":[{"n":"alpha-1.txt"},{"n":"b.txt"}]}"#,
    );
    drain(&mut wire);
    send(&mut m, &mut wire, [Key::character(';', ""), Key::character('a', "")]);
    assert!(m.editor.is_some() && m.fuzzy_jump.holds());
    m.fail("Preview failed".into());
    send(&mut m, &mut wire, [Key::named("Escape", "")]);
    assert!(m.editor.is_none(), "live editor must keep Escape");
    assert!(!m.fuzzy_jump.holds(), "live Jump editor Escape closes Jump");
    assert_eq!(m.error, "Preview failed", "live editor Escape leaves footer error intact");
    wire::finish(wire, reader);
}
