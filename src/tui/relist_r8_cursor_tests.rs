use super::{
    clock,
    r6::{draw_frame, receive, send},
    r8::{settle_three_rows, setup_three_files},
    CLOCK,
};
use crate::jsondoc::Json;
use crate::tui::{
    action_key_tests::drain,
    input::Key,
    model::Model,
    render::{self, Screen},
    wire::{self, text},
};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

#[test]
fn loop4_r8_tui_edit_file_requires_painted_cursor_despite_marks() {
    CLOCK.set(Some(Instant::now()));

    // 1. Marked visible A must never authorize editFile on hidden cursor B under error.
    {
        let (mut m, mut wire, reader, mut screen) = setup_three_files(80, 7);
        m.fail("Preview failed\nDetails on second line".into());
        let frame_a = draw_frame(&mut screen, &m, 80, 7);
        assert!(frame_a.contains("alpha.txt") && !frame_a.contains("beta.txt"));
        m.note_painted_surface(screen.drawn_surface());

        send(&mut m, &mut wire, [Key::character('v', "")]);
        let _ = draw_frame(&mut screen, &m, 80, 7);
        m.note_painted_surface(screen.drawn_surface());

        send(&mut m, &mut wire, [Key::named("Down", "")]);
        settle_three_rows(&mut m, &mut wire);
        assert_eq!(m.cursor, 1);
        let frame_b = draw_frame(&mut screen, &m, 80, 7);
        assert!(!frame_b.contains("beta.txt"));
        m.note_painted_surface(screen.drawn_surface());

        send(&mut m, &mut wire, [Key::character('E', "shift")]);
        assert_eq!(
            m.edit_file, None,
            "unrelated visible mark A must not authorize editFile on hidden cursor B"
        );

        // Once B paints as cursor (with A still marked), fresh E opens B.
        m.resize_body(render::body_height(24));
        m.columns = 80;
        let shown = draw_frame(&mut screen, &m, 80, 24);
        assert!(shown.contains("beta.txt"));
        m.note_painted_surface(screen.drawn_surface());

        send(&mut m, &mut wire, [Key::character('E', "shift")]);
        assert_eq!(m.edit_file, Some(PathBuf::from("/w/beta.txt")));
        wire::finish(wire, reader);
    }

    // 2. Same-batch Down, E from painted marked A at 80x24 must keep edit_file None.
    {
        let (mut m, mut wire, reader, mut screen) = setup_three_files(80, 24);
        let _ = draw_frame(&mut screen, &m, 80, 24);
        m.note_painted_surface(screen.drawn_surface());

        send(&mut m, &mut wire, [Key::character('v', "")]);
        let _ = draw_frame(&mut screen, &m, 80, 24);
        m.note_painted_surface(screen.drawn_surface());

        send(
            &mut m,
            &mut wire,
            [Key::named("Down", ""), Key::character('E', "shift")],
        );
        assert_eq!(m.cursor, 1);
        assert_eq!(
            m.edit_file, None,
            "same-batch Down, E must not open unpainted cursor B even when A is marked"
        );

        let _ = draw_frame(&mut screen, &m, 80, 24);
        m.note_painted_surface(screen.drawn_surface());
        send(&mut m, &mut wire, [Key::character('E', "shift")]);
        assert_eq!(m.edit_file, Some(PathBuf::from("/w/beta.txt")));
        wire::finish(wire, reader);
    }
}

#[test]
fn loop4_r8_tui_range_extend_and_unchanged_paint_stay_linear() {
    CLOCK.set(Some(Instant::now()));

    let (mut wire, reader) = wire::echo_wire();
    let mut m = Model::new(PathBuf::from("/w"), &Json::Null);
    (m.relist.clock, m.relist.origin) = (clock, clock());
    m.track_paint();
    m.preview_visible = false;
    m.resize_body(render::body_height(5));
    m.columns = 80;
    assert_eq!(m.file_capacity(), 1);
    let mut screen = Screen::new();
    m.open(PathBuf::from("/w"), &mut wire).unwrap();
    receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":1,"n":100000}"#);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"r0.txt","source":"1:0:32768"}]}"#,
    );
    receive(&mut m, &mut wire, r#"{"t":"peeked","path":"/","rows":[{"n":"w","d":true}]}"#);
    drain(&mut wire);

    let _ = draw_frame(&mut screen, &m, 80, 5);
    let baseline_surface = screen.drawn_surface();
    m.note_painted_surface(baseline_surface);

    // Extend K times before drawing so intermediate indices 1..K stay unseen.
    const K: usize = 2_000;
    const PAINTS: usize = 2_000;
    for _ in 0..K {
        send(&mut m, &mut wire, [Key::character('J', "shift")]);
    }
    drain(&mut wire);
    assert_eq!(m.selected.len(), K + 1);

    // Deliver only the last 1-row window and draw once.
    receive(
        &mut m,
        &mut wire,
        &format!(
            r#"{{"t":"rows","listing":1,"start":{K},"rows":[{{"n":"r{K}.txt","source":"1:{K}:32768"}}]}}"#
        ),
    );
    let _ = draw_frame(&mut screen, &m, 80, 5);
    let surface = screen.drawn_surface();
    m.note_painted_surface(surface);

    // Intermediate indices remain unseen, so dd must still refuse Trash.
    send(&mut m, &mut wire, [Key::character('d', ""), Key::character('d', "")]);
    assert!(drain(&mut wire).iter().all(|line| text(line, "c") != "trash"));

    // Repeated unchanged paints with U = K - 1 offscreen unseen marks must stay O(1).
    let paint_start = Instant::now();
    for _ in 0..PAINTS {
        m.note_painted_surface(surface);
    }
    let paint_elapsed = paint_start.elapsed();
    assert!(
        paint_elapsed < Duration::from_millis(50),
        "unchanged paint with {K} offscreen unseen marks must stay O(1), took {paint_elapsed:?}"
    );

    // Repeated remember_selection calls on growth-only state must not walk unseen marks.
    let sel_start = Instant::now();
    for _ in 0..PAINTS {
        m.remember_selection();
    }
    let sel_elapsed = sel_start.elapsed();
    assert!(
        sel_elapsed < Duration::from_millis(50),
        "remember_selection with {K} offscreen unseen marks must not walk unseen_marks, took {sel_elapsed:?}"
    );
    wire::finish(wire, reader);
}
