use super::{
    advance, clock,
    r6::{draw_frame, receive, send},
    r8::{settle_three_rows, setup_three_files},
    CLOCK,
};
use crate::jsondoc::{self, Json};
use crate::tui::{
    action_key_tests::drain,
    input::{Decoder, Key},
    model::Model,
    relist::replay_keys,
    render::{self, Screen},
    wire::{self, count, text},
};
use std::{path::PathBuf, time::Instant};

fn feed_batch(m: &mut Model, wire: &mut wire::Wire, bytes: &[u8]) {
    let mut decoder = Decoder::default();
    let keys = decoder.feed(bytes, false);
    assert!(!keys.is_empty(), "decoded batch must produce keys");
    send(m, wire, keys);
}

#[test]
fn loop4_r9_tui_stale_scroll_ctrl_click_never_trashes_wrong_row() {
    CLOCK.set(Some(Instant::now()));

    // 1. Ordinary scroll: 80x6, preview off, A and B of 3 files, top 0, cursor B.
    //    One batch: Down, Ctrl+click (18,3), release, d, d -> slot 0 still displays A.
    {
        let (mut wire, reader) = wire::echo_wire();
        let mut m = Model::new(PathBuf::from("/w"), &Json::Null);
        (m.relist.clock, m.relist.origin) = (clock, clock());
        m.track_paint();
        m.preview_visible = false;
        m.resize_body(render::body_height(6));
        m.columns = 80;
        let mut screen = Screen::new();
        m.open(PathBuf::from("/w"), &mut wire).unwrap();
        receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":1,"n":3}"#);
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"alpha.txt","source":"1:10:32768"},{"n":"beta.txt","source":"1:20:32768"}]}"#,
        );
        receive(&mut m, &mut wire, r#"{"t":"peeked","path":"/","rows":[{"n":"w","d":true}]}"#);
        m.top = 0;
        m.cursor = 1;
        m.last_click = None;
        drain(&mut wire);

        let initial = draw_frame(&mut screen, &m, 80, 6);
        assert!(initial.contains("alpha.txt") && initial.contains("beta.txt"));
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        feed_batch(&mut m, &mut wire, b"\x1b[B\x1b[<16;18;3M\x1b[<16;18;3mdd");
        assert!(
            drain(&mut wire).iter().all(|line| text(line, "c") != "trash"),
            "stale Ctrl+click at slot 0 after Down scroll must not trash B"
        );

        // Positive control: land scrolled window (B, C), repaint, fresh Ctrl+click at (18,3) + dd trashes B.
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"rows","listing":1,"start":1,"rows":[{"n":"beta.txt","source":"1:20:32768"},{"n":"gamma.txt","source":"1:30:32768"}]}"#,
        );
        let scrolled = draw_frame(&mut screen, &m, 80, 6);
        assert!(scrolled.contains("beta.txt") && scrolled.contains("gamma.txt"));
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        feed_batch(&mut m, &mut wire, b"\x1b[<16;18;3M\x1b[<16;18;3m");
        let _ = draw_frame(&mut screen, &m, 80, 6);
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        send(&mut m, &mut wire, [Key::character('d', ""), Key::character('d', "")]);
        let trash = drain(&mut wire)
            .into_iter()
            .find(|line| text(line, "c") == "trash")
            .expect("fresh Ctrl+click after repaint must trash B");
        assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[1]").unwrap()));
        wire::finish(wire, reader);
    }

    // 2. Filtered scroll: 80x6, preview off, 3 matching rows [1, 2, 3], top 0, cursor 2.
    {
        let (mut wire, reader) = wire::echo_wire();
        let mut m = Model::new(PathBuf::from("/w"), &Json::Null);
        (m.relist.clock, m.relist.origin) = (clock, clock());
        m.track_paint();
        m.preview_visible = false;
        m.resize_body(render::body_height(6));
        m.columns = 80;
        let mut screen = Screen::new();
        m.open(PathBuf::from("/w"), &mut wire).unwrap();
        receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":1,"n":4}"#);
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"other.txt","source":"1:0:32768"},{"n":"rep-a.txt","source":"1:1:32768"},{"n":"rep-b.txt","source":"1:2:32768"},{"n":"rep-c.txt","source":"1:3:32768"}]}"#,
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
                r#"{{"t":"filtered","listing":1,"id":{},"query":"rep","rows":[1,2,3]}}"#,
                count(&req, "id")
            ),
        );
        send(&mut m, &mut wire, [Key::named("Return", "")]);
        let _ = replay_keys(&mut m, &crate::tui::keymap::Map::load(), &mut wire).unwrap();
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"rows","listing":1,"start":1,"rows":[{"n":"rep-a.txt","source":"1:1:32768"},{"n":"rep-b.txt","source":"1:2:32768"}]}"#,
        );
        m.name_filter.top = 0;
        m.cursor = 2;
        m.last_click = None;
        drain(&mut wire);

        let initial = draw_frame(&mut screen, &m, 80, 6);
        assert!(initial.contains("rep-a.txt") && initial.contains("rep-b.txt"));
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        feed_batch(&mut m, &mut wire, b"\x1b[B\x1b[<16;18;3M\x1b[<16;18;3mdd");
        assert!(
            drain(&mut wire).iter().all(|line| text(line, "c") != "trash"),
            "stale filtered Ctrl+click at slot 0 after Down scroll must not trash rep-b"
        );

        // Positive control: land scrolled filtered window (rep-b, rep-c), repaint, fresh Ctrl+click + dd trashes [2].
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"rows","listing":1,"start":2,"rows":[{"n":"rep-b.txt","source":"1:2:32768"},{"n":"rep-c.txt","source":"1:3:32768"}]}"#,
        );
        let scrolled = draw_frame(&mut screen, &m, 80, 6);
        assert!(scrolled.contains("rep-b.txt") && scrolled.contains("rep-c.txt"));
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        feed_batch(&mut m, &mut wire, b"\x1b[<16;18;3M\x1b[<16;18;3m");
        let _ = draw_frame(&mut screen, &m, 80, 6);
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        send(&mut m, &mut wire, [Key::character('d', ""), Key::character('d', "")]);
        let trash = drain(&mut wire)
            .into_iter()
            .find(|line| text(line, "c") == "trash")
            .expect("fresh filtered Ctrl+click after repaint must trash rep-b");
        assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[2]").unwrap()));
        wire::finish(wire, reader);
    }
}

#[test]
fn loop4_r9_tui_hidden_replacement_invalidates_old_mark_proof() {
    CLOCK.set(Some(Instant::now()));

    // 1. Changed source and missing source on hidden marked B must invalidate prior proof.
    for replacement in [
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"alpha.txt","source":"1:10:32768"},{"n":"beta.txt","source":"1:21:32768"},{"n":"gamma.txt","source":"1:30:32768"}]}"#,
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"alpha.txt","source":"1:10:32768"},{"n":"beta.txt"},{"n":"gamma.txt","source":"1:30:32768"}]}"#,
    ] {
        let (mut m, mut wire, reader, mut screen) = setup_three_files(80, 24);
        let _ = draw_frame(&mut screen, &m, 80, 24);
        m.note_painted_surface(screen.drawn_surface());

        // Mark visible B (1:20:32768) and return cursor to A; settle and paint with B visibly marked.
        send(&mut m, &mut wire, [Key::named("Down", "")]);
        settle_three_rows(&mut m, &mut wire);
        let _ = draw_frame(&mut screen, &m, 80, 24);
        m.note_painted_surface(screen.drawn_surface());

        send(&mut m, &mut wire, [Key::character('v', "")]);
        assert_eq!(m.selected.iter().copied().collect::<Vec<_>>(), vec![1]);
        send(&mut m, &mut wire, [Key::named("Up", "")]);
        settle_three_rows(&mut m, &mut wire);
        let marked = draw_frame(&mut screen, &m, 80, 24);
        assert!(marked.contains("alpha.txt") && marked.contains("beta.txt"));
        m.note_painted_surface(screen.drawn_surface());

        // Resize to 80x4, land 1-row A window, publish Hidden.
        m.resize_body(render::body_height(4));
        m.columns = 80;
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"alpha.txt","source":"1:10:32768"}]}"#,
        );
        let hidden = draw_frame(&mut screen, &m, 80, 4);
        assert!(!hidden.contains("alpha.txt") && !hidden.contains("beta.txt"));
        m.note_painted_surface(screen.drawn_surface());

        // Return to 80x7 with 2-line error already present and deliver replacement B on same listing.
        m.resize_body(render::body_height(7));
        m.columns = 80;
        m.fail("Preview failed\nDetails on second line".into());
        assert_eq!(m.error_rows(78, render::body_height(7)).len(), 2);
        receive(&mut m, &mut wire, replacement);
        let frame_a = draw_frame(&mut screen, &m, 80, 7);
        assert!(frame_a.contains("alpha.txt") && !frame_a.contains("beta.txt"));
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        // Press both d keys AFTER replacement: zero arm and zero Trash until new B draws.
        send(&mut m, &mut wire, [Key::character('d', "")]);
        assert!(
            m.key_arm.is_empty(),
            "first d must not arm after hidden marked B was replaced"
        );
        advance(200);
        send(&mut m, &mut wire, [Key::character('d', "")]);
        assert!(
            drain(&mut wire).iter().all(|line| text(line, "c") != "trash"),
            "dd must send zero Trash for hidden replaced B"
        );

        // Once new B actually draws at 80x24, fresh dd trashes [1].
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
            .expect("fresh dd after replaced B draws must trash [1]");
        assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[1]").unwrap()));
        wire::finish(wire, reader);
    }

    // 2. Positive control: same-source hidden/scrolled multi-selection preserves proof.
    {
        let (mut m, mut wire, reader, mut screen) = setup_three_files(80, 24);
        let _ = draw_frame(&mut screen, &m, 80, 24);
        m.note_painted_surface(screen.drawn_surface());

        send(&mut m, &mut wire, [Key::character('v', "")]);
        send(&mut m, &mut wire, [Key::named("Down", "")]);
        settle_three_rows(&mut m, &mut wire);
        let _ = draw_frame(&mut screen, &m, 80, 24);
        m.note_painted_surface(screen.drawn_surface());
        send(&mut m, &mut wire, [Key::character('v', "")]);
        send(&mut m, &mut wire, [Key::named("Up", "")]);
        settle_three_rows(&mut m, &mut wire);
        let _ = draw_frame(&mut screen, &m, 80, 24);
        m.note_painted_surface(screen.drawn_surface());

        m.resize_body(render::body_height(4));
        m.columns = 80;
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"alpha.txt","source":"1:10:32768"}]}"#,
        );
        let _ = draw_frame(&mut screen, &m, 80, 4);
        m.note_painted_surface(screen.drawn_surface());

        m.resize_body(render::body_height(7));
        m.columns = 80;
        m.fail("Preview failed\nDetails on second line".into());
        settle_three_rows(&mut m, &mut wire);
        let frame_a = draw_frame(&mut screen, &m, 80, 7);
        assert!(frame_a.contains("alpha.txt") && !frame_a.contains("beta.txt"));
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        send(&mut m, &mut wire, [Key::character('d', "")]);
        advance(200);
        send(&mut m, &mut wire, [Key::character('d', "")]);
        let trash = drain(&mut wire)
            .into_iter()
            .find(|line| text(line, "c") == "trash")
            .expect("same-source multi-selection must still trash [0, 1]");
        assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[0,1]").unwrap()));
        wire::finish(wire, reader);
    }
}
