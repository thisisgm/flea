use super::{
    clock,
    r6::{draw_frame, receive, send},
    CLOCK,
};
use crate::jsondoc::{self, Json};
use crate::tui::{
    action_key_tests::drain,
    input::{Decoder, Key, Pointer},
    keymap::Map,
    model::Model,
    render::{
        self,
        cards::tests::sent,
        frame_tests::model as menu_model,
        menu_layout::{entries, place},
        Screen,
    },
    wire::{self, text},
};
use std::{path::PathBuf, time::Instant};

fn feed_batch(m: &mut Model, wire: &mut wire::Wire, bytes: &[u8]) {
    let mut decoder = Decoder::default();
    let keys = decoder.feed(bytes, false);
    assert!(!keys.is_empty(), "decoded batch must produce keys");
    send(m, wire, keys);
}

fn answer_menu(m: &mut Model, w: &mut wire::Wire, line: &str) {
    let line = line.replace("ID", &m.action_id.to_string());
    m.receive(jsondoc::parse(&line).unwrap(), w).unwrap();
}

fn setup_tracked_menu_model(w: &mut wire::Wire) -> (Model, Screen) {
    let mut m = menu_model();
    (m.relist.clock, m.relist.origin) = (clock, clock());
    m.track_paint();
    m.selected.clear();
    m.cursor = 0;
    m.resize_body(render::body_height(24));
    m.columns = 80;
    // Put notes.txt at the top row (index 0) with concrete source identity.
    if let Some(notes) = m.rows.get(&7).cloned() {
        m.rows.insert(0, notes);
    }
    m.row_sources.insert(0, "1:100:32768".into());
    let mut screen = Screen::new();
    let initial = draw_frame(&mut screen, &m, 80, 24);
    assert!(initial.contains("notes.txt"));
    m.note_painted_surface(screen.drawn_surface());
    drain(w);
    (m, screen)
}

fn open_and_settle_delete_menu(m: &mut Model, w: &mut wire::Wire, screen: &mut Screen) -> usize {
    let map = Map::load();
    send(m, w, [Key::character('m', "")]);
    assert!(m.menu);
    // Match src/tui/run.rs:212-268: replay_keys runs before render::draw on every frame.
    assert!(!crate::tui::relist::replay_keys(m, &map, w).unwrap());
    let pending_frame = draw_frame(screen, m, 80, 24);
    assert!(!pending_frame.is_empty());
    m.note_painted_surface(screen.drawn_surface());
    assert!(
        !screen.drawn_surface().cursor_drawn(),
        "pending menu overlay must clear cursor_drawn on the surface"
    );
    drain(w);
    answer_menu(m, w, r#"{"t":"menuaction","op":"snapshot","id":ID,"ok":true}"#);
    answer_menu(
        m,
        w,
        r#"{"t":"formats","id":ID,"archive":["zip"],"providers":{"taildrop":{"installed":false},"dropbox":{"installed":false}}}"#,
    );
    answer_menu(
        m,
        w,
        r#"{"t":"menuaction","op":"applications","id":ID,"ok":true,"applications":[]}"#,
    );
    drain(w);
    m.menu_view.hidden.clear();
    let delete_index = entries(m, &map)
        .iter()
        .position(|row| row.as_ref().is_some_and(|entry| entry.id == "delete"))
        .expect("delete entry must be offered");
    m.menu_cursor = delete_index;
    assert!(!crate::tui::relist::replay_keys(m, &map, w).unwrap());
    let menu_frame = draw_frame(screen, m, 80, 24);
    assert!(menu_frame.contains("Delete"));
    m.note_painted_surface(screen.drawn_surface());
    assert!(
        !screen.drawn_surface().cursor_drawn(),
        "drawn menu overlay must clear cursor_drawn on the surface"
    );
    drain(w);
    delete_index
}

#[test]
fn loop4_r10_tui_narrow_pane_with_zero_name_cells_never_certifies_row() {
    CLOCK.set(Some(Instant::now()));

    let (mut wire, reader) = wire::echo_wire();
    let mut m = Model::new(PathBuf::from("/w"), &Json::Null);
    (m.relist.clock, m.relist.origin) = (clock, clock());
    m.track_paint();
    m.preview_visible = true;
    m.resize_body(render::body_height(6));
    m.columns = 13;
    let mut screen = Screen::new();
    m.open(PathBuf::from("/w"), &mut wire).unwrap();
    receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":1,"n":2}"#);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"alpha.txt","s":10,"source":"1:10:32768"},{"n":"beta.txt","s":20,"source":"1:20:32768"}]}"#,
    );
    receive(&mut m, &mut wire, r#"{"t":"peeked","path":"/","rows":[{"n":"w","d":true}]}"#);
    m.cursor = 0;
    m.last_click = None;
    drain(&mut wire);

    // 1. 13x6 with preview on: left=1, middle=4, name_width=0 -> zero filename cells drawn.
    let frame_13 = draw_frame(&mut screen, &m, 13, 6);
    assert!(!frame_13.contains("beta.txt"));
    assert!(!screen.drawn_surface().cursor_drawn());
    m.note_painted_surface(screen.drawn_surface());
    drain(&mut wire);

    feed_batch(&mut m, &mut wire, b"\x1b[<16;4;4M\x1b[<16;4;4mdd");
    assert!(m.selected.is_empty(), "13x6 narrow pane must refuse Ctrl+click on unseen B");
    assert!(
        drain(&mut wire).iter().all(|line| text(line, "c") != "trash"),
        "13x6 narrow pane must never send Trash"
    );

    // 2. 14x6 with preview on: left=2, middle=4, name_width=0 -> still zero filename cells.
    m.columns = 14;
    let _ = draw_frame(&mut screen, &m, 14, 6);
    assert!(!screen.drawn_surface().cursor_drawn());
    m.note_painted_surface(screen.drawn_surface());
    drain(&mut wire);

    feed_batch(&mut m, &mut wire, b"\x1b[<16;5;4M\x1b[<16;5;4mdd");
    assert!(m.selected.is_empty(), "14x6 narrow pane must refuse Ctrl+click on unseen B");
    assert!(
        drain(&mut wire).iter().all(|line| text(line, "c") != "trash"),
        "14x6 narrow pane must never send Trash"
    );

    // 3. 15x6 with preview on: left=2, middle=5, name_width=1 -> only ellipsis renders, zero name chars.
    m.columns = 15;
    let _ = draw_frame(&mut screen, &m, 15, 6);
    assert!(!screen.drawn_surface().cursor_drawn());
    m.note_painted_surface(screen.drawn_surface());
    drain(&mut wire);

    feed_batch(&mut m, &mut wire, b"\x1b[<16;5;4M\x1b[<16;5;4mdd");
    assert!(m.selected.is_empty(), "15x6 ellipsis-only pane must refuse Ctrl+click on B");
    assert!(
        drain(&mut wire).iter().all(|line| text(line, "c") != "trash"),
        "15x6 ellipsis-only pane must never send Trash"
    );

    // 4. Positive control: resize to 18x6 with preview on (left=2, middle=6, name_width=2 -> "b...").
    m.columns = 18;
    let frame_18 = draw_frame(&mut screen, &m, 18, 6);
    assert!(frame_18.contains('b'), "18x6 must render identifiable filename cells for beta.txt");
    assert!(screen.drawn_surface().cursor_drawn());
    m.note_painted_surface(screen.drawn_surface());
    drain(&mut wire);

    feed_batch(&mut m, &mut wire, b"\x1b[<16;5;4M\x1b[<16;5;4mdd");
    let trash = drain(&mut wire)
        .into_iter()
        .find(|line| text(line, "c") == "trash")
        .expect("fresh Ctrl+click + dd once B's filename draws must trash [1]");
    assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[1]").unwrap()));
    wire::finish(wire, reader);
}

#[test]
fn loop4_r10_tui_file_menu_delete_revalidates_proven_target() {
    CLOCK.set(Some(Instant::now()));

    // 1. Keyboard Return activation on Delete Permanently after menu draws -> Cancel-focused card + 1 snapshot.
    {
        let (mut wire, reader) = wire::echo_wire();
        let (mut m, mut screen) = setup_tracked_menu_model(&mut wire);
        let _ = open_and_settle_delete_menu(&mut m, &mut wire, &mut screen);

        send(&mut m, &mut wire, [Key::named("Return", "")]);
        assert!(!m.menu);
        let deletion = m
            .deletion
            .as_ref()
            .expect("Delete Permanently via Return must open confirmation card");
        assert!(!deletion.destructive, "Delete card must open Cancel-focused");
        assert_eq!(
            sent(&drain(&mut wire), "menuaction", "snapshot").len(),
            1,
            "Delete Permanently via Return must send one snapshot"
        );
        wire::finish(wire, reader);
    }

    // 2. Pointer activation on Delete Permanently after menu draws -> Cancel-focused card + 1 snapshot.
    {
        let (mut wire, reader) = wire::echo_wire();
        let (mut m, mut screen) = setup_tracked_menu_model(&mut wire);
        let delete_index = open_and_settle_delete_menu(&mut m, &mut wire, &mut screen);

        let map = Map::load();
        let rows = entries(&m, &map);
        let p = place(&m, &rows);
        let click_x = p.x + 2;
        let click_y = p.y + 2 + (delete_index - p.top);
        let mut click = Key::named("Pointer", "");
        click.pointer = Some(Pointer {
            button: 0,
            x: click_x,
            y: click_y,
            released: false,
            motion: false,
        });
        send(&mut m, &mut wire, [click]);
        assert!(!m.menu);
        let deletion = m
            .deletion
            .as_ref()
            .expect("Delete Permanently via pointer must open confirmation card");
        assert!(!deletion.destructive, "Delete card must open Cancel-focused");
        assert_eq!(
            sent(&drain(&mut wire), "menuaction", "snapshot").len(),
            1,
            "Delete Permanently via pointer must send one snapshot"
        );
        wire::finish(wire, reader);
    }

    // 3. Negative control: underlying target changes while menu is open -> Return is refused cleanly.
    {
        let (mut wire, reader) = wire::echo_wire();
        let (mut m, mut screen) = setup_tracked_menu_model(&mut wire);
        let _ = open_and_settle_delete_menu(&mut m, &mut wire, &mut screen);

        // Replace row 0 with a different source while menu stays open.
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"rows","start":0,"rows":[{"n":"notes.txt","s":12,"source":"1:999:32768"}]}"#,
        );
        drain(&mut wire);

        send(&mut m, &mut wire, [Key::named("Return", "")]);
        assert!(!m.menu);
        assert!(
            m.deletion.is_none(),
            "changed target while menu was open must refuse Delete Permanently"
        );
        assert!(
            sent(&drain(&mut wire), "menuaction", "snapshot").is_empty(),
            "changed target must send zero snapshot requests"
        );
        wire::finish(wire, reader);
    }

    // 4. Negative control: menu opened before target ever painted -> refused (zero blanket overlay permission).
    {
        let (mut wire, reader) = wire::echo_wire();
        let mut m = menu_model();
        (m.relist.clock, m.relist.origin) = (clock, clock());
        m.track_paint();
        m.selected.clear();
        m.cursor = 0;
        m.resize_body(render::body_height(24));
        m.columns = 80;
        if let Some(notes) = m.rows.get(&7).cloned() {
            m.rows.insert(0, notes);
        }
        m.row_sources.insert(0, "1:100:32768".into());
        let mut screen = Screen::new();
        // Do NOT publish the initial listing frame before opening m.
        let _ = open_and_settle_delete_menu(&mut m, &mut wire, &mut screen);

        send(&mut m, &mut wire, [Key::named("Return", "")]);
        assert!(!m.menu);
        assert!(
            m.deletion.is_none(),
            "menu opened on unproven target must refuse Delete Permanently"
        );
        assert!(
            sent(&drain(&mut wire), "menuaction", "snapshot").is_empty(),
            "unproven menu target must send zero snapshot requests"
        );
        wire::finish(wire, reader);
    }
}

#[test]
fn loop4_r11_tui_file_menu_proof_cleared_on_close_open_and_relist() {
    CLOCK.set(Some(Instant::now()));

    // 1. Non-vacuous positive check: production replay_keys + menu draw preserves menu_target.
    {
        let (mut wire, reader) = wire::echo_wire();
        let (mut m, mut screen) = setup_tracked_menu_model(&mut wire);
        let _ = open_and_settle_delete_menu(&mut m, &mut wire, &mut screen);
        assert!(m.relist.input.take_menu_target().is_some(), "menu_target must survive replay_keys");
        wire::finish(wire, reader);
    }

    // 2. Escape dismisses menu, clears menu_target, and reopening before repaint refuses Return.
    {
        let (mut wire, reader) = wire::echo_wire();
        let (mut m, mut screen) = setup_tracked_menu_model(&mut wire);
        let _ = open_and_settle_delete_menu(&mut m, &mut wire, &mut screen);
        send(&mut m, &mut wire, [Key::named("Escape", "")]);
        assert!(!m.menu && m.relist.input.take_menu_target().is_none(), "Escape must clear menu_target");
        let _ = open_and_settle_delete_menu(&mut m, &mut wire, &mut screen);
        send(&mut m, &mut wire, [Key::named("Return", "")]);
        assert!(m.deletion.is_none(), "reopened menu before listing repaint must refuse Delete");
        assert!(sent(&drain(&mut wire), "menuaction", "snapshot").is_empty());
        wire::finish(wire, reader);
    }

    // 3. Outside pointer click dismisses menu and clears menu_target.
    {
        let (mut wire, reader) = wire::echo_wire();
        let (mut m, mut screen) = setup_tracked_menu_model(&mut wire);
        let _ = open_and_settle_delete_menu(&mut m, &mut wire, &mut screen);
        let mut outside = Key::named("Pointer", "");
        outside.pointer = Some(Pointer { button: 0, x: 1, y: 1, released: false, motion: false });
        send(&mut m, &mut wire, [outside]);
        assert!(!m.menu && m.relist.input.take_menu_target().is_none(), "outside click must clear proof");
        wire::finish(wire, reader);
    }

    // 4. Different-folder Model::open clears menu_target immediately before any reply arrives.
    {
        let (mut wire, reader) = wire::echo_wire();
        let (mut m, mut screen) = setup_tracked_menu_model(&mut wire);
        m.last_directory = Some(m.path.clone());
        let _ = open_and_settle_delete_menu(&mut m, &mut wire, &mut screen);
        m.open(PathBuf::from("/fx/v/other"), &mut wire).unwrap();
        assert!(m.relist.input.take_menu_target().is_none(), "different-folder open must clear proof");
        wire::finish(wire, reader);
    }

    // 5. Same-folder relist arriving while menu is open invalidates rows and clears menu_target.
    {
        let (mut wire, reader) = wire::echo_wire();
        let (mut m, mut screen) = setup_tracked_menu_model(&mut wire);
        m.last_directory = Some(m.path.clone());
        let _ = open_and_settle_delete_menu(&mut m, &mut wire, &mut screen);
        let path = m.path.clone();
        m.open(path.clone(), &mut wire).unwrap();
        let listed = format!(r#"{{"t":"listed","path":"{}","listing":2,"n":1}}"#, path.display());
        receive(&mut m, &mut wire, &listed);
        receive(&mut m, &mut wire, r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"notes.txt","s":99,"source":"1:100:32768"}]}"#);
        drain(&mut wire);
        let map = Map::load();
        assert!(!crate::tui::relist::replay_keys(&mut m, &map, &mut wire).unwrap());
        let _ = draw_frame(&mut screen, &m, 80, 24);
        m.note_painted_surface(screen.drawn_surface());
        send(&mut m, &mut wire, [Key::named("Return", "")]);
        assert!(m.deletion.is_none(), "same-folder relist while menu is open must refuse Delete");
        assert!(sent(&drain(&mut wire), "menuaction", "snapshot").is_empty());
        assert!(m.relist.input.take_menu_target().is_none());
        wire::finish(wire, reader);
    }

    // 6. Failed menuaction reply closes menu and clears menu_target.
    {
        let (mut wire, reader) = wire::echo_wire();
        let (mut m, mut screen) = setup_tracked_menu_model(&mut wire);
        let map = Map::load();
        send(&mut m, &mut wire, [Key::character('m', "")]);
        assert!(!crate::tui::relist::replay_keys(&mut m, &map, &mut wire).unwrap());
        let _ = draw_frame(&mut screen, &m, 80, 24);
        m.note_painted_surface(screen.drawn_surface());
        answer_menu(&mut m, &mut wire, r#"{"t":"menuaction","op":"snapshot","id":ID,"ok":false,"error":"gone"}"#);
        assert!(!m.menu && m.relist.input.take_menu_target().is_none(), "failed menuaction must clear proof");
        wire::finish(wire, reader);
    }
}
