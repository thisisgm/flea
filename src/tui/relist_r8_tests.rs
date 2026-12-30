use super::{
    advance, clock,
    r6::{draw_frame, receive, send},
    CLOCK,
};
use crate::jsondoc::{self, Json};
use crate::tui::{
    action_key_tests::drain,
    input::{Key, Pointer},
    model::Model,
    relist::replay_keys,
    render::{self, Screen},
    wire::{self, count, text},
};
use std::{path::PathBuf, time::Instant};

pub(super) fn setup_three_files(
    columns: usize,
    lines: usize,
) -> (Model, wire::Wire, std::thread::JoinHandle<()>, Screen) {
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

pub(super) fn settle_three_rows(m: &mut Model, wire: &mut wire::Wire) {
    drain(wire);
    receive(
        m,
        wire,
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"alpha.txt","source":"1:10:32768"},{"n":"beta.txt","source":"1:20:32768"},{"n":"gamma.txt","source":"1:30:32768"}]}"#,
    );
    drain(wire);
}

#[test]
fn loop4_r8_tui_hidden_resize_and_ctrl_click_preserve_unseen_marks() {
    CLOCK.set(Some(Instant::now()));

    // 1. Resize 80x7 -> 80x4 (Hidden) -> 80x7 and clear_painted must never drop unseen marks.
    for via_clear in [false, true] {
        let (mut m, mut wire, reader, mut screen) = setup_three_files(80, 7);
        m.fail("Preview failed\nDetails on second line".into());
        assert_eq!(m.error_rows(78, render::body_height(7)).len(), 2);

        let frame_a = draw_frame(&mut screen, &m, 80, 7);
        assert!(frame_a.contains("alpha.txt") && !frame_a.contains("beta.txt"));
        m.note_painted_surface(screen.drawn_surface());

        // Move Down to hidden B, settle, draw, mark B, then move Up to A and settle.
        send(&mut m, &mut wire, [Key::named("Down", "")]);
        settle_three_rows(&mut m, &mut wire);
        let _ = draw_frame(&mut screen, &m, 80, 7);
        m.note_painted_surface(screen.drawn_surface());

        send(&mut m, &mut wire, [Key::character('v', "")]);
        assert_eq!(m.selected.iter().copied().collect::<Vec<_>>(), vec![1]);
        let _ = draw_frame(&mut screen, &m, 80, 7);
        m.note_painted_surface(screen.drawn_surface());

        send(&mut m, &mut wire, [Key::named("Up", "")]);
        settle_three_rows(&mut m, &mut wire);
        assert_eq!(m.cursor, 0);
        let _ = draw_frame(&mut screen, &m, 80, 7);
        m.note_painted_surface(screen.drawn_surface());

        if via_clear {
            screen.clear();
            m.clear_painted();
        } else {
            m.resize_body(render::body_height(4));
            m.columns = 80;
            let hidden = draw_frame(&mut screen, &m, 80, 4);
            assert!(!hidden.contains("alpha.txt") && !hidden.contains("beta.txt"));
            m.note_painted_surface(screen.drawn_surface());

            m.resize_body(render::body_height(7));
            m.columns = 80;
            settle_three_rows(&mut m, &mut wire);
        }

        let back = draw_frame(&mut screen, &m, 80, 7);
        assert!(back.contains("alpha.txt") && !back.contains("beta.txt"));
        m.note_painted_surface(screen.drawn_surface());

        // Toggle visible A on then off; hidden B remains the sole mark and stays unseen.
        send(&mut m, &mut wire, [Key::character('v', "")]);
        let _ = draw_frame(&mut screen, &m, 80, 7);
        m.note_painted_surface(screen.drawn_surface());

        send(&mut m, &mut wire, [Key::character('v', "")]);
        let after = draw_frame(&mut screen, &m, 80, 7);
        assert!(!after.contains("beta.txt"));
        m.note_painted_surface(screen.drawn_surface());
        assert_eq!(m.selected.iter().copied().collect::<Vec<_>>(), vec![1]);
        drain(&mut wire);

        send(&mut m, &mut wire, [Key::character('d', "")]);
        assert!(
            m.key_arm.is_empty(),
            "via_clear={via_clear}: d must not arm while B was never shown"
        );
        advance(200);
        send(&mut m, &mut wire, [Key::character('d', "")]);
        assert!(
            drain(&mut wire).iter().all(|line| text(line, "c") != "trash"),
            "via_clear={via_clear}: dd must send zero Trash for unseen B"
        );

        // Once B becomes visible at 80x24 and draws, fresh dd trashes [1].
        m.resize_body(render::body_height(24));
        m.columns = 80;
        let shown = draw_frame(&mut screen, &m, 80, 24);
        assert!(shown.contains("beta.txt"));
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        send(&mut m, &mut wire, [Key::character('d', "")]);
        advance(200);
        send(&mut m, &mut wire, [Key::character('d', "")]);
        let trash = drain(&mut wire)
            .into_iter()
            .find(|line| text(line, "c") == "trash")
            .expect("fresh dd after B draws must trash [1]");
        assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[1]").unwrap()));
        wire::finish(wire, reader);
    }

    // 2. Ctrl+click on error-covered row B with visible A already marked must track B as unseen.
    {
        let (mut m, mut wire, reader, mut screen) = setup_three_files(80, 7);
        m.fail("Preview failed\nDetails on second line".into());
        let frame_a = draw_frame(&mut screen, &m, 80, 7);
        assert!(frame_a.contains("alpha.txt") && !frame_a.contains("beta.txt"));
        m.note_painted_surface(screen.drawn_surface());

        // Mark visible A and paint.
        send(&mut m, &mut wire, [Key::character('v', "")]);
        let _ = draw_frame(&mut screen, &m, 80, 7);
        m.note_painted_surface(screen.drawn_surface());

        // Ctrl+click on error-covered row B (offset 1 -> BODY_ROW + 1).
        let (left, _, _) = render::panes(m.columns, m.preview_visible);
        let mut click = Key::named("Pointer", "ctrl");
        click.pointer = Some(Pointer {
            button: 0,
            x: left + 2,
            y: render::BODY_ROW + 1,
            released: false,
            motion: false,
        });
        send(&mut m, &mut wire, [click]);
        assert_eq!(m.selected.iter().copied().collect::<Vec<_>>(), vec![0, 1]);
        let _ = draw_frame(&mut screen, &m, 80, 7);
        m.note_painted_surface(screen.drawn_surface());

        // Unmark A via Ctrl+click on A, leaving only hidden B selected.
        let mut unclick_a = Key::named("Pointer", "ctrl");
        unclick_a.pointer = Some(Pointer {
            button: 0,
            x: left + 2,
            y: render::BODY_ROW,
            released: false,
            motion: false,
        });
        send(&mut m, &mut wire, [unclick_a]);
        assert_eq!(m.selected.iter().copied().collect::<Vec<_>>(), vec![1]);
        let _ = draw_frame(&mut screen, &m, 80, 7);
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        send(&mut m, &mut wire, [Key::character('d', "")]);
        assert!(m.key_arm.is_empty(), "d must not arm unseen Ctrl+clicked B");
        advance(200);
        send(&mut m, &mut wire, [Key::character('d', "")]);
        assert!(
            drain(&mut wire).iter().all(|line| text(line, "c") != "trash"),
            "dd must send zero Trash for unseen Ctrl+clicked B"
        );

        // Show B at 80x24 and verify fresh dd trashes [1].
        m.resize_body(render::body_height(24));
        m.columns = 80;
        let shown = draw_frame(&mut screen, &m, 80, 24);
        assert!(shown.contains("beta.txt"));
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        send(&mut m, &mut wire, [Key::character('d', ""), Key::character('d', "")]);
        let trash = drain(&mut wire)
            .into_iter()
            .find(|line| text(line, "c") == "trash")
            .expect("fresh dd after Ctrl+clicked B draws must trash [1]");
        assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[1]").unwrap()));
        wire::finish(wire, reader);
    }

    // 3. Real-paint production control for filtered Ctrl+A on [1, 2].
    {
        let (mut wire, reader) = wire::echo_wire();
        let mut m = Model::new(PathBuf::from("/w"), &Json::Null);
        (m.relist.clock, m.relist.origin) = (clock, clock());
        m.track_paint();
        m.preview_visible = false;
        m.resize_body(render::body_height(24));
        m.columns = 80;
        let mut screen = Screen::new();
        m.open(PathBuf::from("/w"), &mut wire).unwrap();
        receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":1,"n":4}"#);
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"other.txt","source":"1:0:32768"},{"n":"report-a.txt","source":"1:1:32768"},{"n":"report-b.txt","source":"1:2:32768"},{"n":"unrelated.txt","source":"1:3:32768"}]}"#,
        );
        receive(&mut m, &mut wire, r#"{"t":"peeked","path":"/","rows":[{"n":"w","d":true}]}"#);
        drain(&mut wire);

        send(&mut m, &mut wire, "/rep".chars().map(|ch| Key::character(ch, "")));
        let req = drain(&mut wire)
            .into_iter()
            .rev()
            .find(|line| text(line, "c") == "filter")
            .expect("filter request sent");
        receive(
            &mut m,
            &mut wire,
            &format!(
                r#"{{"t":"filtered","listing":1,"id":{},"query":"rep","rows":[1,2]}}"#,
                count(&req, "id")
            ),
        );
        send(&mut m, &mut wire, [Key::named("Return", "")]);
        let _ = replay_keys(&mut m, &crate::tui::keymap::Map::load(), &mut wire).unwrap();
        let before = draw_frame(&mut screen, &m, 80, 24);
        assert!(before.contains("report-a.txt") && before.contains("report-b.txt"));
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        // Ctrl+A, d, d without an intervening draw sends zero Trash.
        send(
            &mut m,
            &mut wire,
            [
                Key::character('A', "ctrl"),
                Key::character('d', ""),
                Key::character('d', ""),
            ],
        );
        assert!(drain(&mut wire).iter().all(|line| text(line, "c") != "trash"));

        // After painting the selected filtered rows, fresh dd trashes [1, 2].
        let _ = draw_frame(&mut screen, &m, 80, 24);
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);
        send(&mut m, &mut wire, [Key::character('d', ""), Key::character('d', "")]);
        let trash = drain(&mut wire)
            .into_iter()
            .find(|line| text(line, "c") == "trash")
            .expect("painted Ctrl+A selection must trash [1, 2]");
        assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[1,2]").unwrap()));
        wire::finish(wire, reader);
    }
}
