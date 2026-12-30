use super::*;
use crate::jsondoc::{self, Json};
use crate::tui::{keymap::Map, render, theme::Theme, wire};
use std::time::Duration;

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
