use super::{
    advance, clock,
    r6::{draw_frame, receive, send},
    r8::setup_three_files,
    CLOCK,
};
use crate::jsondoc::{self, Json};
use crate::tui::{
    action_key_tests::drain,
    input::{Decoder, Key, Pointer},
    model::Model,
    render::{self, Screen},
    wire::{self, count, text},
};
use std::{path::PathBuf, time::Instant};

fn setup_two_files(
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
    receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":1,"n":2}"#);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"alpha.txt","source":"1:10:32768"},{"n":"beta.txt","source":"1:20:32768"}]}"#,
    );
    receive(&mut m, &mut wire, r#"{"t":"peeked","path":"/","rows":[{"n":"w","d":true}]}"#);
    drain(&mut wire);
    (m, wire, reader, Screen::new())
}

fn pointer_click(mods: &str, x: usize, y: usize) -> Key {
    let mut key = Key::named("Pointer", mods);
    key.pointer = Some(Pointer {
        button: 0,
        x,
        y,
        released: false,
        motion: false,
    });
    key
}

#[test]
fn loop4_r9_tui_narrowing_or_mixing_bulk_or_range_never_certifies_unseen() {
    CLOCK.set(Some(Instant::now()));

    // 1. (a) 80x7 error fixture with A, B (only A visible):
    //    v marks A, V inverts to B, v adds A, paint, v removes A, paint, dd -> refused until B paints.
    {
        let (mut m, mut wire, reader, mut screen) = setup_two_files(80, 7);
        m.fail("Preview failed\nDetails on second line".into());
        let frame_a = draw_frame(&mut screen, &m, 80, 7);
        assert!(frame_a.contains("alpha.txt") && !frame_a.contains("beta.txt"));
        m.note_painted_surface(screen.drawn_surface());

        send(&mut m, &mut wire, [Key::character('v', "")]);
        let _ = draw_frame(&mut screen, &m, 80, 7);
        m.note_painted_surface(screen.drawn_surface());

        send(&mut m, &mut wire, [Key::character('V', "shift")]);
        assert_eq!(m.selected.iter().copied().collect::<Vec<_>>(), vec![1]);
        let _ = draw_frame(&mut screen, &m, 80, 7);
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        // Verify d is refused immediately after V invert to hidden B.
        send(&mut m, &mut wire, [Key::character('d', "")]);
        assert!(m.key_arm.is_empty(), "d must be refused on unseen inverted B");

        // Add A individually, paint A, remove A, paint A, then press dd.
        send(&mut m, &mut wire, [Key::character('v', "")]);
        assert_eq!(m.selected.iter().copied().collect::<Vec<_>>(), vec![0, 1]);
        let _ = draw_frame(&mut screen, &m, 80, 7);
        m.note_painted_surface(screen.drawn_surface());

        send(&mut m, &mut wire, [Key::character('v', "")]);
        assert_eq!(m.selected.iter().copied().collect::<Vec<_>>(), vec![1]);
        let _ = draw_frame(&mut screen, &m, 80, 7);
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        send(&mut m, &mut wire, [Key::character('d', "")]);
        assert!(
            m.key_arm.is_empty(),
            "adding and removing A must never certify unseen inverted B"
        );
        advance(200);
        send(&mut m, &mut wire, [Key::character('d', "")]);
        assert!(
            drain(&mut wire).iter().all(|line| text(line, "c") != "trash"),
            "dd must send zero Trash for never-shown B"
        );

        // Positive control: once B paints at 80x24, fresh dd trashes [1].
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
            .expect("fresh dd after B paints must trash [1]");
        assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[1]").unwrap()));
        wire::finish(wire, reader);
    }

    // 2. (b) Error-covered Shift+click is refused cleanly; Shift+click across painted endpoints
    //    with an unseen interior B (sparse held rows {0, 2}) keeps interior B blocked until B paints.
    {
        let (mut m, mut wire, reader, mut screen) = setup_three_files(80, 7);
        m.fail("Preview failed\nDetails on second line".into());
        let frame_a = draw_frame(&mut screen, &m, 80, 7);
        assert!(frame_a.contains("alpha.txt") && !frame_a.contains("beta.txt"));
        m.note_painted_surface(screen.drawn_surface());

        let (left, _, _) = render::panes(m.columns, m.preview_visible);
        send(&mut m, &mut wire, [pointer_click("shift", left + 2, render::BODY_ROW + 2)]);
        assert!(
            m.selected.is_empty(),
            "Shift+click on error-covered slot must not mutate selection"
        );

        // Sparse held rows {0, 2} on an uncovered 80x24 frame: slot 0 is A (0), slot 1 is C (2).
        m.error.clear();
        m.resize_body(render::body_height(24));
        m.columns = 80;
        m.rows.remove(&1);
        m.row_sources.remove(&1);
        let sparse = draw_frame(&mut screen, &m, 80, 24);
        assert!(sparse.contains("alpha.txt") && sparse.contains("gamma.txt") && !sparse.contains("beta.txt"));
        m.note_painted_surface(screen.drawn_surface());

        send(&mut m, &mut wire, [pointer_click("shift", left + 2, render::BODY_ROW + 1)]);
        assert_eq!(m.selected.iter().copied().collect::<Vec<_>>(), vec![0, 1, 2]);

        send(&mut m, &mut wire, [pointer_click("ctrl", left + 2, render::BODY_ROW + 1)]);
        assert_eq!(m.selected.iter().copied().collect::<Vec<_>>(), vec![0, 1]);
        let _ = draw_frame(&mut screen, &m, 80, 24);
        m.note_painted_surface(screen.drawn_surface());

        send(&mut m, &mut wire, [pointer_click("ctrl", left + 2, render::BODY_ROW)]);
        assert_eq!(m.selected.iter().copied().collect::<Vec<_>>(), vec![1]);
        let _ = draw_frame(&mut screen, &m, 80, 24);
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        send(&mut m, &mut wire, [Key::character('d', "")]);
        assert!(
            m.key_arm.is_empty(),
            "removing endpoints A and C must never authorize unseen interior B"
        );
        advance(200);
        send(&mut m, &mut wire, [Key::character('d', "")]);
        assert!(
            drain(&mut wire).iter().all(|line| text(line, "c") != "trash"),
            "dd must send zero Trash for unseen interior B"
        );

        // Positive control: once B lands and paints at 80x24, fresh dd trashes [1].
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"alpha.txt","source":"1:10:32768"},{"n":"beta.txt","source":"1:20:32768"},{"n":"gamma.txt","source":"1:30:32768"}]}"#,
        );
        let shown = draw_frame(&mut screen, &m, 80, 24);
        assert!(shown.contains("beta.txt"));
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        send(&mut m, &mut wire, [Key::character('d', ""), Key::character('d', "")]);
        let trash = drain(&mut wire)
            .into_iter()
            .find(|line| text(line, "c") == "trash")
            .expect("fresh dd after interior B paints must trash [1]");
        assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[1]").unwrap()));
        wire::finish(wire, reader);
    }

    // 3. Controls: unpainted same-batch Ctrl+A, d, d is refused; painted Ctrl+A trashes all.
    {
        let (mut m, mut wire, reader, mut screen) = setup_three_files(80, 24);
        let _ = draw_frame(&mut screen, &m, 80, 24);
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        send(
            &mut m,
            &mut wire,
            [
                Key::character('A', "ctrl"),
                Key::character('d', ""),
                Key::character('d', ""),
            ],
        );
        assert!(
            drain(&mut wire).iter().all(|line| text(line, "c") != "trash"),
            "same-batch unpainted Ctrl+A, d, d must send zero Trash"
        );

        let _ = draw_frame(&mut screen, &m, 80, 24);
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        send(&mut m, &mut wire, [Key::character('d', ""), Key::character('d', "")]);
        let trash = drain(&mut wire)
            .into_iter()
            .find(|line| text(line, "c") == "trash")
            .expect("painted Ctrl+A must trash [0, 1, 2]");
        assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[0,1,2]").unwrap()));
        wire::finish(wire, reader);
    }
}

#[test]
fn loop4_r9_tui_jump_suggestions_overlay_never_certifies_covered_row() {
    CLOCK.set(Some(Instant::now()));

    let setup_suggestion_frame = || {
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
        receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":1,"n":2}"#);
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"alpha.txt","source":"1:10:32768"}]}"#,
        );
        receive(&mut m, &mut wire, r#"{"t":"peeked","path":"/","rows":[{"n":"w","d":true}]}"#);
        drain(&mut wire);

        let frame_a = draw_frame(&mut screen, &m, 80, 5);
        assert!(frame_a.contains("alpha.txt") && !frame_a.contains("beta.txt"));
        m.note_painted_surface(screen.drawn_surface());

        // Send Shift+J and : together: selects A and B, moves cursor to B, opens path editor.
        send(
            &mut m,
            &mut wire,
            [Key::character('J', "shift"), Key::character(':', "")],
        );
        assert_eq!(m.selected.iter().copied().collect::<Vec<_>>(), vec![0, 1]);
        assert!(m.editor.as_ref().is_some_and(|e| e.kind == "path"));
        let jump_req = drain(&mut wire)
            .into_iter()
            .rev()
            .find(|line| text(line, "c") == "jump")
            .expect("pathBar sends jump request");

        // Supply matching jumped reply with favourite /other before B's window paints.
        receive(
            &mut m,
            &mut wire,
            &format!(
                r#"{{"t":"jumped","id":{},"favourites":["/other"]}}"#,
                count(&jump_req, "id")
            ),
        );
        // Land 1-row window at start 1 (beta.txt) and draw with suggestion open.
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"rows","listing":1,"start":1,"rows":[{"n":"beta.txt","source":"1:20:32768"}]}"#,
        );
        let suggested = draw_frame(&mut screen, &m, 80, 5);
        assert!(suggested.contains("/other"), "suggestion must overwrite file line");
        assert!(
            !suggested.contains("beta.txt"),
            "beta.txt must not appear under suggestion overlay"
        );
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);
        (m, wire, reader, screen)
    };

    // 1. (a) Escape + Up together, land A and paint, remove A with v, press dd -> zero Trash for B.
    {
        let (mut m, mut wire, reader, mut screen) = setup_suggestion_frame();
        send(&mut m, &mut wire, [Key::named("Escape", ""), Key::named("Up", "")]);
        assert!(m.editor.is_none());
        assert_eq!(m.cursor, 0);
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"alpha.txt","source":"1:10:32768"}]}"#,
        );
        let frame_a = draw_frame(&mut screen, &m, 80, 5);
        assert!(frame_a.contains("alpha.txt") && !frame_a.contains("beta.txt"));
        m.note_painted_surface(screen.drawn_surface());

        send(&mut m, &mut wire, [Key::character('v', "")]);
        assert_eq!(m.selected.iter().copied().collect::<Vec<_>>(), vec![1]);
        let _ = draw_frame(&mut screen, &m, 80, 5);
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        send(&mut m, &mut wire, [Key::character('d', "")]);
        assert!(
            m.key_arm.is_empty(),
            "suggestion-covered B must never arm Trash"
        );
        advance(200);
        send(&mut m, &mut wire, [Key::character('d', "")]);
        assert!(
            drain(&mut wire).iter().all(|line| text(line, "c") != "trash"),
            "suggestion-covered B must send zero Trash"
        );

        // Positive control: move to B, genuinely paint B with suggestion closed, dd trashes [1].
        send(&mut m, &mut wire, [Key::named("Down", "")]);
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"rows","listing":1,"start":1,"rows":[{"n":"beta.txt","source":"1:20:32768"}]}"#,
        );
        let shown = draw_frame(&mut screen, &m, 80, 5);
        assert!(shown.contains("beta.txt"));
        m.note_painted_surface(screen.drawn_surface());
        drain(&mut wire);

        send(&mut m, &mut wire, [Key::character('d', ""), Key::character('d', "")]);
        let trash = drain(&mut wire)
            .into_iter()
            .find(|line| text(line, "c") == "trash")
            .expect("fresh dd after B genuinely paints must trash [1]");
        assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[1]").unwrap()));
        wire::finish(wire, reader);
    }

    // 2. (b) Same suggestion frame: CSI 27 u Escape + E in one batch -> edit_file stays None;
    //    after genuinely painting B, fresh E opens beta.txt.
    {
        let (mut m, mut wire, reader, mut screen) = setup_suggestion_frame();
        let mut decoder = Decoder::default();
        let keys = decoder.feed(b"\x1b[27uE", false);
        assert_eq!(keys.len(), 2);
        send(&mut m, &mut wire, keys);
        assert!(m.editor.is_none());
        assert_eq!(
            m.edit_file, None,
            "suggestion-covered cursor B must not open editFile on Escape+E"
        );

        // Positive control: genuinely paint B without suggestions, then E opens beta.txt.
        let shown = draw_frame(&mut screen, &m, 80, 5);
        assert!(shown.contains("beta.txt"));
        m.note_painted_surface(screen.drawn_surface());
        send(&mut m, &mut wire, [Key::character('E', "shift")]);
        assert_eq!(m.edit_file, Some(PathBuf::from("/w/beta.txt")));
        wire::finish(wire, reader);
    }
}
