use super::*;
use crate::jsondoc::{self, Json};
use crate::tui::{
    action_key_tests::drain, actions, input::Key, keymap::Map, model::Model,
    render::{self, DrawnSurface}, theme::Theme, wire,
};
use std::{path::PathBuf, time::Duration};

#[test]
fn screen_drawn_surface_and_note_painted_reuse_snapshot() {
    let (mut wire, reader) = wire::echo_wire();
    let mut m = Model::new(PathBuf::from("/w"), &Json::Null);
    m.track_paint();
    m.open(PathBuf::from("/w"), &mut wire).unwrap();
    m.receive(
        jsondoc::parse(r#"{"t":"listed","path":"/w","listing":1,"n":1}"#).unwrap(),
        &mut wire,
    )
    .unwrap();
    m.receive(
        jsondoc::parse(
            r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"a.txt","source":"1:10:32768"}]}"#,
        )
        .unwrap(),
        &mut wire,
    )
    .unwrap();

    let theme = Theme::from_text("");
    let map = Map::load();
    let now = Instant::now();
    let mut screen = render::Screen::new();
    let mut out = Vec::new();

    m.resize_body(render::body_height(24));
    m.columns = 80;
    screen
        .draw_to(
            &m,
            &theme,
            &map,
            render::TerminalSize {
                columns: 80,
                lines: 24,
            },
            Duration::ZERO,
            now,
            &mut out,
        )
        .unwrap();
    assert!(screen.drawn_surface().cursor_drawn());
    assert!(!screen.drawn_surface().marked_drawn());
    assert_eq!(screen.drawn_slots(), &[Some(0)]);
    m.note_painted_surface(screen.drawn_surface());
    let first_ptr = m
        .relist
        .input
        .painted_snapshot_ptr()
        .expect("snapshot recorded");

    // Unchanged draw attempt reuses the exact snapshot allocation.
    m.note_painted_surface(screen.drawn_surface());
    assert_eq!(m.relist.input.painted_snapshot_ptr(), Some(first_ptr));

    // Undersized 80x4 notice reports Hidden and clears tracked snapshot.
    out.clear();
    m.resize_body(render::body_height(4));
    screen
        .draw_to(
            &m,
            &theme,
            &map,
            render::TerminalSize {
                columns: 80,
                lines: 4,
            },
            Duration::ZERO,
            now,
            &mut out,
        )
        .unwrap();
    assert_eq!(screen.drawn_surface(), DrawnSurface::Hidden);
    m.note_painted_surface(screen.drawn_surface());
    assert_eq!(m.relist.input.painted_snapshot_ptr(), None);
    assert!(!m.relist.input.can_arm_direct(&m, "trashArm"));
    assert!(!m.relist.input.can_arm_direct(&m, "pasteArm"));
    assert!(!m.relist.input.can_act_on_rows(&m, "pasteLink"));

    // Empty folder at 80x24 reports visible Listing: allows pasteArm/pasteLink, refuses trashArm.
    m.receive(
        jsondoc::parse(r#"{"t":"listed","path":"/w","listing":2,"n":0}"#).unwrap(),
        &mut wire,
    )
    .unwrap();
    m.resize_body(render::body_height(24));
    out.clear();
    screen
        .draw_to(
            &m,
            &theme,
            &map,
            render::TerminalSize {
                columns: 80,
                lines: 24,
            },
            Duration::ZERO,
            now,
            &mut out,
        )
        .unwrap();
    assert_ne!(screen.drawn_surface(), DrawnSurface::Hidden);
    assert!(!screen.drawn_surface().cursor_drawn());
    assert!(!screen.drawn_surface().marked_drawn());
    m.note_painted_surface(screen.drawn_surface());
    assert!(!m.relist.input.can_arm_direct(&m, "trashArm"));
    assert!(m.relist.input.can_arm_direct(&m, "pasteArm"));
    assert!(m.relist.input.can_act_on_rows(&m, "pasteLink"));

    screen.clear();
    assert_eq!(screen.drawn_surface(), DrawnSurface::Hidden);
    wire::finish(wire, reader);
}

#[test]
fn unseen_marks_growth_and_unchanged_paint_never_walk_unseen_set() {
    let (mut wire, reader) = wire::echo_wire();
    let mut m = Model::new(PathBuf::from("/w"), &Json::Null);
    m.track_paint();
    m.preview_visible = false;
    m.resize_body(render::body_height(5));
    m.columns = 80;
    assert_eq!(m.file_capacity(), 1);
    m.open(PathBuf::from("/w"), &mut wire).unwrap();
    m.receive(
        jsondoc::parse(r#"{"t":"listed","path":"/w","listing":1,"n":100000}"#).unwrap(),
        &mut wire,
    )
    .unwrap();
    m.receive(
        jsondoc::parse(
            r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"r0.txt","source":"1:0:32768"}]}"#,
        )
        .unwrap(),
        &mut wire,
    )
    .unwrap();
    drain(&mut wire);

    let theme = Theme::from_text("");
    let map = Map::load();
    let now = Instant::now();
    let mut screen = render::Screen::new();
    let mut out = Vec::new();

    screen
        .draw_to(
            &m,
            &theme,
            &map,
            render::TerminalSize {
                columns: 80,
                lines: 5,
            },
            Duration::ZERO,
            now,
            &mut out,
        )
        .unwrap();
    m.note_painted_surface(screen.drawn_surface());
    let _ = m.relist.input.take_unseen_probes();

    // K growth-only Shift+J extensions before painting must do zero unseen-set retain walks.
    const K: usize = 500;
    for _ in 0..K {
        actions::key(&mut m, &Key::character('J', "shift"), &map, &mut wire).unwrap();
    }
    drain(&mut wire);
    assert_eq!(m.selected.len(), K + 1);
    assert_eq!(m.relist.input.unseen_marks_len(), K);
    assert_eq!(
        m.relist.input.take_unseen_probes(),
        (0, 0),
        "growth-only Shift+J extensions must never walk unseen_marks"
    );

    // Deliver only the last 1-row window and paint once: only the 1 visible slot is probed.
    m.receive(
        jsondoc::parse(&format!(
            r#"{{"t":"rows","listing":1,"start":{K},"rows":[{{"n":"r{K}.txt","source":"1:{K}:32768"}}]}}"#
        ))
        .unwrap(),
        &mut wire,
    )
    .unwrap();
    out.clear();
    screen
        .draw_to(
            &m,
            &theme,
            &map,
            render::TerminalSize {
                columns: 80,
                lines: 5,
            },
            Duration::ZERO,
            now,
            &mut out,
        )
        .unwrap();
    m.note_painted_surface(screen.drawn_surface());
    assert_eq!(
        m.relist.input.take_unseen_probes(),
        (0, 1),
        "changed 1-slot paint probes only the single visible slot"
    );
    assert_eq!(m.relist.input.unseen_marks_len(), K - 1);

    // Repeated unchanged paints with K - 1 offscreen unseen marks must hit O(1) reuse.
    for _ in 0..50 {
        m.note_painted_surface(screen.drawn_surface());
    }
    assert_eq!(
        m.relist.input.take_unseen_probes(),
        (0, 0),
        "unchanged frames must skip unseen-set and viewport walks"
    );

    // Repeated unchanged waiting-filter frames with a matching painted slot and unseen marks reuse FrameKey in O(1).
    m.apply_filter("r5".into(), &mut wire).unwrap();
    let req = drain(&mut wire)
        .into_iter()
        .rev()
        .find(|line| wire::text(line, "c") == "filter")
        .expect("filter request sent");
    assert!(m.name_filter.waiting);
    assert_eq!(m.visible(), vec![K], "waiting filter must match held slot r500.txt");
    out.clear();
    screen
        .draw_to(
            &m,
            &theme,
            &map,
            render::TerminalSize {
                columns: 80,
                lines: 5,
            },
            Duration::ZERO,
            now,
            &mut out,
        )
        .unwrap();
    m.note_painted_surface(screen.drawn_surface());
    assert_eq!(
        m.relist.input.take_unseen_probes(),
        (0, 1),
        "initial waiting-filter paint with matching slot must probe that 1 slot"
    );
    for _ in 0..20 {
        m.note_painted_surface(screen.drawn_surface());
    }
    assert_eq!(
        m.relist.input.take_unseen_probes(),
        (0, 0),
        "unchanged waiting-filter frames must skip visible() and unseen walks"
    );
    // Negative control: forcing a FrameKey miss on each repeat must probe the 1 matching slot every time.
    for _ in 0..5 {
        m.rows_rev = m.rows_rev.wrapping_add(1);
        m.note_painted_surface(screen.drawn_surface());
    }
    assert_eq!(
        m.relist.input.take_unseen_probes(),
        (0, 5),
        "forced waiting-filter cache misses must increment viewport probes"
    );

    // Bulk removal via filter reply reconciles unseen_marks cleanly in O(min(S, U)).
    m.receive(
        jsondoc::parse(&format!(
            r#"{{"t":"filtered","id":{},"query":"r5","n":100000,"rows":[{K}],"listing":1}}"#,
            wire::count(&req, "id")
        ))
        .unwrap(),
        &mut wire,
    )
    .unwrap();
    assert_eq!(m.selected.len(), 1);
    assert_eq!(m.relist.input.unseen_marks_len(), 0);
    let (sync_probes, _) = m.relist.input.take_unseen_probes();
    assert_eq!(sync_probes, 1);
    wire::finish(wire, reader);
}
