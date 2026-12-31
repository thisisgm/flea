use super::{
    advance, clock,
    r6::{draw_frame, receive, send},
    CLOCK,
};
use crate::jsondoc::{self, Json};
use crate::tui::{
    action_key_tests::drain,
    input::{Decoder, Key},
    keymap::Map,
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

fn new_tracked_model(
    columns: usize,
    lines: usize,
    preview_visible: bool,
    listed_n: usize,
    rows_json: &str,
) -> (Model, wire::Wire, std::thread::JoinHandle<()>, Screen) {
    let (mut wire, reader) = wire::echo_wire();
    let mut m = Model::new(PathBuf::from("/w"), &Json::Null);
    (m.relist.clock, m.relist.origin) = (clock, clock());
    m.track_paint();
    m.preview_visible = preview_visible;
    m.resize_body(render::body_height(lines));
    m.columns = columns;
    m.open(PathBuf::from("/w"), &mut wire).unwrap();
    receive(&mut m, &mut wire, &format!(r#"{{"t":"listed","path":"/w","listing":1,"n":{listed_n}}}"#));
    receive(&mut m, &mut wire, rows_json);
    receive(&mut m, &mut wire, r#"{"t":"peeked","path":"/","rows":[{"n":"w","d":true}]}"#);
    drain(&mut wire);
    (m, wire, reader, Screen::new())
}

#[test]
fn loop4_r10_tui_painted_slot_and_pane_bounds_govern_pointer_hits() {
    CLOCK.set(Some(Instant::now()));

    // 1. Sparse post-Escape filter frame: clicking report-b.txt on the second line removes row 2,
    //    never row 1, and never sends Trash for row 2.
    {
        let (mut m, mut wire, reader, mut screen) = new_tracked_model(
            80,
            24,
            false,
            4,
            r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"other.txt","source":"1:0:32768"},{"n":"report-a.txt","source":"1:1:32768"},{"n":"report-b.txt","source":"1:2:32768"},{"n":"unrelated.txt","source":"1:3:32768"}]}"#,
        );
        // Accept /rep with Down to browse, settle [1, 2], select all with Ctrl+A, and paint.
        send(&mut m, &mut wire, "/rep".chars().map(|ch| Key::character(ch, "")));
        let req = drain(&mut wire)
            .into_iter()
            .rev()
            .find(|line| text(line, "c") == "filter")
            .expect("filter request sent");
        receive(
            &mut m,
            &mut wire,
            &format!(r#"{{"t":"filtered","listing":1,"id":{},"query":"rep","rows":[1,2]}}"#, count(&req, "id")),
        );
        send(&mut m, &mut wire, [Key::named("Down", "")]);
        let _ = replay_keys(&mut m, &Map::load(), &mut wire).unwrap();
        assert!(m.editor.is_none());
        send(&mut m, &mut wire, [Key::character('A', "ctrl")]);
        assert_eq!(m.selected.iter().copied().collect::<Vec<_>>(), vec![1, 2]);
        let marked = draw_frame(&mut screen, &m, 80, 24);
        assert!(marked.contains("report-a.txt") && marked.contains("report-b.txt"));
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        // Press Escape to clear the filter and delay the full-window refill; publish sparse frame.
        send(&mut m, &mut wire, [Key::named("Escape", "")]);
        assert!(m.filter.is_empty() && m.top == 0);
        assert_eq!(m.rows.keys().copied().collect::<Vec<_>>(), vec![1, 2]);
        let sparse = draw_frame(&mut screen, &m, 80, 24);
        assert!(sparse.contains("report-a.txt") && sparse.contains("report-b.txt"));
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        // Ctrl+click on the second file line (report-b.txt), release, and dd in one batch.
        feed_batch(&mut m, &mut wire, b"\x1b[<16;18;4M\x1b[<16;18;4mdd");
        assert_eq!(
            m.selected.iter().copied().collect::<Vec<_>>(),
            vec![1],
            "clicking report-b.txt on sparse line 2 must remove row 2, keeping row 1"
        );
        let trash = drain(&mut wire)
            .into_iter()
            .find(|line| text(line, "c") == "trash")
            .expect("remaining painted row 1 may be trashed");
        assert_eq!(
            trash.get("rows"),
            Some(&jsondoc::parse("[1]").unwrap()),
            "deselected report-b.txt (row 2) must never be trashed"
        );
        wire::finish(wire, reader);
    }

    // 2. Alt+P horizontal pane bounds: column 60 was in preview on the painted 80x24 frame.
    //    Alt+P + Ctrl+click (60, 4) + release + dd in one batch must be rejected cleanly;
    //    after repaint with preview off, the same click + dd succeeds for B.
    {
        let (mut m, mut wire, reader, mut screen) = new_tracked_model(
            80,
            24,
            true,
            2,
            r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"alpha.txt","source":"1:10:32768"},{"n":"beta.txt","source":"1:20:32768"}]}"#,
        );
        m.cursor = 0;
        m.last_click = None;

        let initial = draw_frame(&mut screen, &m, 80, 24);
        assert!(initial.contains("alpha.txt") && initial.contains("beta.txt"));
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        feed_batch(&mut m, &mut wire, b"\x1bp\x1b[<16;60;4M\x1b[<16;60;4mdd");
        assert!(!m.preview_visible);
        assert!(
            m.selected.is_empty(),
            "Ctrl+click outside painted pane bounds after Alt+P must not mark B"
        );
        assert!(
            drain(&mut wire).iter().all(|line| text(line, "c") != "trash"),
            "Alt+P + out-of-bounds Ctrl+click + dd must send zero Trash"
        );

        // Direct painted horizontal bounds check without clearing painted state.
        m.preview_visible = true;
        let _ = draw_frame(&mut screen, &m, 80, 24);
        m.note_painted_surface(screen.drawn_surface());
        m.preview_visible = false;
        feed_batch(&mut m, &mut wire, b"\x1b[<16;60;4M\x1b[<16;60;4m");
        assert!(
            m.selected.is_empty(),
            "column 60 outside painted [18, 49) pane bounds must be rejected"
        );

        // Positive control: repaint with preview off, then fresh Ctrl+click (60, 4) + dd trashes [1].
        let expanded = draw_frame(&mut screen, &m, 80, 24);
        assert!(expanded.contains("alpha.txt") && expanded.contains("beta.txt"));
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        feed_batch(&mut m, &mut wire, b"\x1b[<16;60;4M\x1b[<16;60;4m");
        assert_eq!(m.selected.iter().copied().collect::<Vec<_>>(), vec![1]);
        let _ = draw_frame(&mut screen, &m, 80, 24);
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        send(&mut m, &mut wire, [Key::character('d', ""), Key::character('d', "")]);
        let trash = drain(&mut wire)
            .into_iter()
            .find(|line| text(line, "c") == "trash")
            .expect("fresh Ctrl+click (60, 4) after repaint must trash B");
        assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[1]").unwrap()));
        wire::finish(wire, reader);
    }
}

#[test]
fn loop4_r10_tui_discarded_matching_reply_invalidates_selected_mark_proof() {
    CLOCK.set(Some(Instant::now()));

    let run_filtered_case = |delayed_row0: &str, expect_refused: bool, label: &str| {
        let (mut m, mut wire, reader, mut screen) = new_tracked_model(
            80,
            5,
            false,
            2,
            r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"alpha.txt","s":10,"source":"1:10:32768"}]}"#,
        );
        assert_eq!(m.file_capacity(), 1);

        // Accept filter matching [0, 1] with 1 slot.
        send(&mut m, &mut wire, "/.txt".chars().map(|ch| Key::character(ch, "")));
        let req = drain(&mut wire)
            .into_iter()
            .rev()
            .find(|line| text(line, "c") == "filter")
            .expect("filter request sent");
        receive(
            &mut m,
            &mut wire,
            &format!(r#"{{"t":"filtered","listing":1,"id":{},"query":".txt","rows":[0,1]}}"#, count(&req, "id")),
        );
        send(&mut m, &mut wire, [Key::named("Return", "")]);
        let _ = replay_keys(&mut m, &Map::load(), &mut wire).unwrap();

        // Paint A at 0, mark A with v, paint again.
        let frame_a = draw_frame(&mut screen, &m, 80, 5);
        assert!(frame_a.contains("alpha.txt"));
        m.note_painted_surface(screen.drawn_surface());
        send(&mut m, &mut wire, [Key::character('v', "")]);
        assert_eq!(m.selected.iter().copied().collect::<Vec<_>>(), vec![0]);
        let _ = draw_frame(&mut screen, &m, 80, 5);
        m.note_painted_surface(screen.drawn_surface());

        // Move Down, land B at 1, paint B (only B is held).
        send(&mut m, &mut wire, [Key::named("Down", "")]);
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"rows","listing":1,"start":1,"rows":[{"n":"beta.txt","s":20,"source":"1:20:32768"}]}"#,
        );
        assert_eq!(m.rows.keys().copied().collect::<Vec<_>>(), vec![1]);
        let frame_b = draw_frame(&mut screen, &m, 80, 5);
        assert!(frame_b.contains("beta.txt") && !frame_b.contains("alpha.txt"));
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        // Send Up then Down together: Up requests row 0, Down returns to loaded B at 1.
        send(&mut m, &mut wire, [Key::named("Up", ""), Key::named("Down", "")]);
        assert_eq!(m.cursor, 1);
        drain(&mut wire);

        // Deliver delayed same-listing row 0 reply while viewport slice is [1].
        receive(&mut m, &mut wire, delayed_row0);
        assert_eq!(
            m.rows.keys().copied().collect::<Vec<_>>(),
            vec![1],
            "{label}: offscreen row 0 must not bloat held viewport rows"
        );
        let _ = draw_frame(&mut screen, &m, 80, 5);
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        send(&mut m, &mut wire, [Key::character('d', "")]);
        if expect_refused {
            assert!(m.key_arm.is_empty(), "{label}: first d must not arm");
            advance(200);
            send(&mut m, &mut wire, [Key::character('d', "")]);
            assert!(
                drain(&mut wire).iter().all(|line| text(line, "c") != "trash"),
                "{label}: dd must send zero Trash until replacement A paints"
            );

            // Positive control: move Up, land and paint replacement A, then fresh dd trashes [0].
            send(&mut m, &mut wire, [Key::named("Up", "")]);
            receive(&mut m, &mut wire, delayed_row0);
            let shown = draw_frame(&mut screen, &m, 80, 5);
            assert!(shown.contains("alpha.txt"));
            m.note_painted_surface(screen.drawn_surface());
            drain(&mut wire);

            send(&mut m, &mut wire, [Key::character('d', ""), Key::character('d', "")]);
            let trash = drain(&mut wire)
                .into_iter()
                .find(|line| text(line, "c") == "trash")
                .expect("fresh dd after replacement A paints must trash [0]");
            assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[0]").unwrap()));
        } else {
            advance(200);
            send(&mut m, &mut wire, [Key::character('d', "")]);
            let trash = drain(&mut wire)
                .into_iter()
                .find(|line| text(line, "c") == "trash")
                .expect("unchanged source positive control must trash [0]");
            assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[0]").unwrap()));
        }
        wire::finish(wire, reader);
    };

    run_filtered_case(
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"alpha.txt","s":10,"source":"1:11:32768"}]}"#,
        true,
        "changed source",
    );
    run_filtered_case(
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"alpha.txt","s":10}]}"#,
        true,
        "missing source",
    );
    run_filtered_case(
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"alpha.txt","s":999,"source":"1:10:32768"}]}"#,
        true,
        "changed size with matching source",
    );
    run_filtered_case(
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"alpha.txt","s":10,"source":"1:10:32768"}]}"#,
        false,
        "unchanged positive control",
    );

    // Off-top tagged contents search reply (contents.rs early return when start != m.top).
    {
        let (mut m, mut wire, reader, mut screen) = new_tracked_model(
            80,
            6,
            false,
            2,
            r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"alpha.txt","source":"1:10:32768"},{"n":"beta.txt","source":"1:20:32768"}]}"#,
        );
        m.find.mode = true;
        assert!(crate::tui::contents::start(&mut m, "needle".into(), PathBuf::from("/w"), &mut wire).unwrap());
        let g = m.find.next;
        receive(&mut m, &mut wire, &format!(r#"{{"t":"listed","gen":{g},"listing":1,"path":"/w","n":2}}"#));
        receive(
            &mut m,
            &mut wire,
            &format!(r#"{{"t":"contentsmatches","gen":{g},"listing":1,"start":0,"matches":[{{"row":0,"path":"alpha.txt","pathBytes":"616c7068612e747874","lineNo":1,"line":"needle","operable":true}}]}}"#),
        );
        receive(
            &mut m,
            &mut wire,
            &format!(r#"{{"t":"rows","gen":{g},"listing":1,"start":0,"rows":[{{"n":"alpha.txt","s":10,"source":"1:10:32768"}}]}}"#),
        );
        receive(&mut m, &mut wire, &format!(r#"{{"t":"searched","gen":{g},"cancelled":false,"walking":false,"scanned":2,"n":2}}"#));
        assert_eq!(m.file_capacity(), 1);
        let frame_a = draw_frame(&mut screen, &m, 80, 6);
        assert!(frame_a.contains("alpha.txt"));
        m.note_painted_surface(screen.drawn_surface());

        send(&mut m, &mut wire, [Key::character('v', "")]);
        let _ = draw_frame(&mut screen, &m, 80, 6);
        m.note_painted_surface(screen.drawn_surface());
        send(&mut m, &mut wire, [Key::named("Down", "")]);
        assert_eq!(m.top, 1);
        receive(
            &mut m,
            &mut wire,
            &format!(r#"{{"t":"contentsmatches","gen":{g},"listing":1,"start":1,"matches":[{{"row":1,"path":"beta.txt","pathBytes":"626574612e747874","lineNo":2,"line":"needle","operable":true}}]}}"#),
        );
        receive(
            &mut m,
            &mut wire,
            &format!(r#"{{"t":"rows","gen":{g},"listing":1,"start":1,"rows":[{{"n":"beta.txt","s":20,"source":"1:20:32768"}}]}}"#),
        );
        let frame_b = draw_frame(&mut screen, &m, 80, 6);
        assert!(frame_b.contains("beta.txt"));
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        // Deliver off-top tagged contents reply for start 0 with changed source 1:11:32768.
        receive(
            &mut m,
            &mut wire,
            &format!(r#"{{"t":"contentsmatches","gen":{g},"listing":1,"start":0,"matches":[{{"row":0,"path":"alpha.txt","pathBytes":"616c7068612e747874","lineNo":1,"line":"needle","operable":true}}]}}"#),
        );
        receive(
            &mut m,
            &mut wire,
            &format!(r#"{{"t":"rows","gen":{g},"listing":1,"start":0,"rows":[{{"n":"alpha.txt","s":10,"source":"1:11:32768"}}]}}"#),
        );
        assert_eq!(m.rows.keys().copied().collect::<Vec<_>>(), vec![1]);
        let _ = draw_frame(&mut screen, &m, 80, 6);
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        send(&mut m, &mut wire, [Key::character('d', "")]);
        assert!(m.key_arm.is_empty(), "off-top tagged source change must block arm");
        advance(200);
        send(&mut m, &mut wire, [Key::character('d', "")]);
        assert!(
            drain(&mut wire).iter().all(|line| text(line, "c") != "trash"),
            "off-top tagged source change must block Trash until replacement A paints"
        );
        wire::finish(wire, reader);
    }
}
