use super::{advance, clock, r6::{draw_frame, receive, send}, CLOCK};
use crate::jsondoc::{self, Json};
use crate::tui::{
    action_key_tests::drain, detail, input::{Decoder, Key}, keymap::Map, model::Model,
    relist::replay_keys,
    render::{self, cards::tests::sent, frame_tests::model as menu_model, menu_layout::entries, Screen},
    wire::{self, count, text},
};
use std::{path::PathBuf, time::{Duration, Instant}};

pub(super) fn feed_batch(m: &mut Model, wire: &mut wire::Wire, bytes: &[u8]) {
    let mut decoder = Decoder::default();
    let keys = decoder.feed(bytes, false);
    assert!(!keys.is_empty(), "decoded batch must produce keys");
    send(m, wire, keys);
}

pub(super) fn tracked_model(
    columns: usize, lines: usize, preview_visible: bool, listed_n: usize, rows_json: &str,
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
    (m.cursor, m.last_click) = (0, None);
    drain(&mut wire);
    (m, wire, reader, Screen::new())
}

pub(super) fn paint(screen: &mut Screen, m: &mut Model, columns: usize, lines: usize) -> String {
    let out = draw_frame(screen, m, columns, lines);
    m.note_painted_surface(screen.drawn_surface());
    out
}

pub(super) fn start_settled_contents(
    columns: usize, lines: usize, total: usize, matches_json: &str, rows_json: &str,
) -> (Model, wire::Wire, std::thread::JoinHandle<()>, Screen, usize) {
    let (mut m, mut wire, reader, screen) = tracked_model(
        columns, lines, false, total,
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"alpha.txt","s":10,"source":"1:10:32768"}]}"#,
    );
    m.find.mode = true;
    assert!(crate::tui::contents::start(&mut m, "needle".into(), PathBuf::from("/w"), &mut wire).unwrap());
    let g = m.find.next;
    receive(&mut m, &mut wire, &format!(r#"{{"t":"listed","gen":{g},"listing":1,"path":"/w","n":{total}}}"#));
    receive(&mut m, &mut wire, &matches_json.replace("GEN", &g.to_string()));
    receive(&mut m, &mut wire, &rows_json.replace("GEN", &g.to_string()));
    receive(&mut m, &mut wire, &format!(r#"{{"t":"searched","gen":{g},"cancelled":false,"walking":false,"scanned":{total},"n":{total},"ms":1.0}}"#));
    assert!(m.error.is_empty() && !m.searching);
    (m.cursor, m.last_click) = (0, None);
    drain(&mut wire);
    (m, wire, reader, screen, g)
}

#[test]
fn loop4_r12_tui_detail_column_and_reply_exposure_updates_hit_slots() {
    CLOCK.set(Some(Instant::now()));

    // 1. Mode -> I -> Owner at 30x6 with preview on: beta.txt becomes newly visible without rows_rev changing.
    {
        let (mut m, mut wire, reader, mut screen) = tracked_model(
            30, 6, true, 2,
            r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"a","p":33188,"source":"1:10:32768"},{"n":"beta.txt","p":33188,"source":"1:20:32768"}]}"#,
        );
        m.detail.mode = detail::Column::Mode;
        let frame_mode = paint(&mut screen, &mut m, 30, 6);
        assert!(frame_mode.contains("0644") && !frame_mode.contains("beta.t"));

        let rev_before = m.rows_rev;
        send(&mut m, &mut wire, [Key::character('I', "shift")]);
        assert_eq!((m.detail.mode, m.rows_rev), (detail::Column::Owner, rev_before));
        assert!(paint(&mut screen, &mut m, 30, 6).contains("beta.t"));
        drain(&mut wire);

        feed_batch(&mut m, &mut wire, b"\x1b[<16;8;4M\x1b[<16;8;4mdd");
        assert_eq!(m.selected.iter().copied().collect::<Vec<_>>(), vec![1]);
        let trash = drain(&mut wire).into_iter().find(|l| text(l, "c") == "trash")
            .expect("Ctrl+click on newly visible beta.txt + dd must trash [1]");
        assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[1]").unwrap()));
        wire::finish(wire, reader);
    }

    // 2. Reverse direction: owner reply on non-cursor row hides beta.txt without touching rows_rev.
    {
        let (mut m, mut wire, reader, mut screen) = tracked_model(
            30, 6, true, 2,
            r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"a","p":33188,"source":"1:10:32768"},{"n":"beta.txt","p":33188,"source":"1:20:32768"}]}"#,
        );
        m.detail.mode = detail::Column::Owner;
        assert!(paint(&mut screen, &mut m, 30, 6).contains("beta.t"));
        drain(&mut wire);

        let rev_before = m.rows_rev;
        detail::prepare(&mut m, &mut wire).unwrap();
        let req0 = drain(&mut wire).into_iter().find(|l| text(l, "c") == "owner").expect("owner req 0");
        receive(&mut m, &mut wire, &format!(r#"{{"t":"owner","row":0,"token":{},"owner":""}}"#, count(&req0, "token")));
        detail::prepare(&mut m, &mut wire).unwrap();
        let req1 = drain(&mut wire).into_iter().find(|l| text(l, "c") == "owner").expect("owner req 1");
        receive(&mut m, &mut wire, &format!(r#"{{"t":"owner","row":1,"token":{},"owner":"root"}}"#, count(&req1, "token")));
        assert_eq!(m.rows_rev, rev_before);

        let hidden = paint(&mut screen, &mut m, 30, 6);
        assert!(hidden.contains("root") && !hidden.contains("beta.t"));
        drain(&mut wire);

        feed_batch(&mut m, &mut wire, b"\x1b[<16;8;4M\x1b[<16;8;4m");
        assert!(m.selected.is_empty() && m.cursor == 0, "owner reply hiding beta.txt must block Ctrl+click");

        // Unchanged-frame probe stays 0 when slot exposure does not change.
        send(&mut m, &mut wire, [Key::character('v', "")]);
        let _ = paint(&mut screen, &mut m, 30, 6);
        let _ = m.relist.input.take_unseen_probes();
        for _ in 0..10 { m.note_painted_surface(screen.drawn_surface()); }
        assert_eq!(m.relist.input.take_unseen_probes(), (0, 0));
        wire::finish(wire, reader);
    }

    // 3. Reverse direction: dirsized reply on non-cursor dir hides beta without touching rows_rev.
    {
        let (mut m, mut wire, reader, mut screen) = tracked_model(
            33, 6, true, 2,
            r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"a","p":33188,"source":"1:10:32768"},{"n":"beta","d":true,"p":16877,"source":"1:20:16877"}]}"#,
        );
        m.folder_items = true;
        m.detail.mode = detail::Column::Size;
        assert!(paint(&mut screen, &mut m, 33, 6).contains("beta"));

        let rev_before = m.rows_rev;
        receive(&mut m, &mut wire, r#"{"t":"fsinfo","path":"/w","fs":"ext4","free":1000,"class":"local"}"#);
        let now = clock();
        m.request_sizes(&mut wire, now).unwrap();
        m.request_sizes(&mut wire, now + Duration::from_millis(200)).unwrap();
        drain(&mut wire);
        receive(&mut m, &mut wire, r#"{"t":"dirsized","row":1,"items":1,"partial":false}"#);
        assert_eq!(m.rows_rev, rev_before);
        assert!(!paint(&mut screen, &mut m, 33, 6).contains("beta"));
        drain(&mut wire);

        feed_batch(&mut m, &mut wire, b"\x1b[<16;10;4M\x1b[<16;10;4m");
        assert!(m.selected.is_empty() && m.cursor == 0, "dirsized reply hiding beta must block Ctrl+click");
        wire::finish(wire, reader);
    }
}

#[test]
fn loop4_r12_tui_discarded_overlapping_contents_page_evicts_contradicted_row() {
    CLOCK.set(Some(Instant::now()));

    let run_overlap = |overlap_b: &str, expect_refused: bool, recover: bool, label: &str| {
        let (mut m, mut wire, reader, mut screen, g) = start_settled_contents(
            80, 8, 3,
            r#"{"t":"contentsmatches","gen":GEN,"listing":1,"start":0,"matches":[{"row":0,"path":"alpha.txt","pathBytes":"616c7068612e747874","lineNo":1,"line":"needle","operable":true},{"row":1,"path":"beta.txt","pathBytes":"626574612e747874","lineNo":2,"line":"needle","operable":true}]}"#,
            r#"{"t":"rows","gen":GEN,"listing":1,"start":0,"rows":[{"n":"alpha.txt","s":10,"source":"1:10:32768"},{"n":"beta.txt","s":20,"source":"1:20:32768"}]}"#,
        );
        assert_eq!(m.file_capacity(), 2);
        let initial = paint(&mut screen, &mut m, 80, 8);
        assert!(initial.contains("alpha.txt") && initial.contains("beta.txt"));

        // Ctrl+click B (row 5 -> body_y 2 -> slot 1) and paint the mark with 1:20:32768.
        feed_batch(&mut m, &mut wire, b"\x1b[<16;18;5M\x1b[<16;18;5m");
        assert_eq!((m.cursor, m.selected.iter().copied().collect::<Vec<_>>()), (1, vec![1]));
        let _ = paint(&mut screen, &mut m, 80, 8);
        drain(&mut wire);

        // Up, Down, Down, Up in one batch: first requested window starts at 0; final cursor and top are 1.
        send(&mut m, &mut wire, [Key::named("Up", ""), Key::named("Down", ""), Key::named("Down", ""), Key::named("Up", "")]);
        assert_eq!((m.cursor, m.top), (1, 1));
        drain(&mut wire);

        // Deliver only the first overlapping [0, 1] pair (start=0 != m.top=1).
        receive(&mut m, &mut wire, &format!(r#"{{"t":"contentsmatches","gen":{g},"listing":1,"start":0,"matches":[{{"row":0,"path":"alpha.txt","pathBytes":"616c7068612e747874","lineNo":1,"line":"needle","operable":true}},{{"row":1,"path":"beta.txt","pathBytes":"626574612e747874","lineNo":2,"line":"needle","operable":true}}]}}"#));
        receive(&mut m, &mut wire, &format!(r#"{{"t":"rows","gen":{g},"listing":1,"start":0,"rows":[{{"n":"alpha.txt","s":10,"source":"1:10:32768"}},{overlap_b}]}}"#));
        let _ = paint(&mut screen, &mut m, 80, 8);
        drain(&mut wire);

        send(&mut m, &mut wire, [Key::character('d', "")]);
        if expect_refused {
            assert!(m.key_arm.is_empty(), "{label}: first d must refuse stale B");
            advance(200);
            send(&mut m, &mut wire, [Key::character('d', "")]);
            assert!(drain(&mut wire).iter().all(|l| text(l, "c") != "trash"), "{label}: dd must send zero Trash");
            if recover {
                receive(&mut m, &mut wire, &format!(r#"{{"t":"contentsmatches","gen":{g},"listing":1,"start":1,"matches":[{{"row":1,"path":"beta.txt","pathBytes":"626574612e747874","lineNo":2,"line":"needle","operable":true}},{{"row":2,"path":"gamma.txt","pathBytes":"67616d6d612e747874","lineNo":3,"line":"needle","operable":true}}]}}"#));
                receive(&mut m, &mut wire, &format!(r#"{{"t":"rows","gen":{g},"listing":1,"start":1,"rows":[{{"n":"beta.txt","s":20,"source":"1:21:32768"}},{{"n":"gamma.txt","s":30,"source":"1:30:32768"}}]}}"#));
                let fresh = paint(&mut screen, &mut m, 80, 8);
                assert!(fresh.contains("beta.txt") && fresh.contains("gamma.txt"));
                drain(&mut wire);

                send(&mut m, &mut wire, [Key::character('d', ""), Key::character('d', "")]);
                let trash = drain(&mut wire).into_iter().find(|l| text(l, "c") == "trash")
                    .expect("fresh accepted B must recover and allow Trash [1]");
                assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[1]").unwrap()));
            }
        } else {
            advance(200);
            send(&mut m, &mut wire, [Key::character('d', "")]);
            let trash = drain(&mut wire).into_iter().find(|l| text(l, "c") == "trash")
                .expect("unchanged overlapping B must remain valid and allow Trash [1]");
            assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[1]").unwrap()));
        }
        wire::finish(wire, reader);
    };

    run_overlap(r#"{"n":"beta.txt","s":20,"source":"1:21:32768"}"#, true, true, "changed source overlap");
    run_overlap(r#"{"n":"beta.txt","s":20}"#, true, false, "missing source overlap");
    run_overlap(r#"{"n":"beta.txt","s":20,"source":"1:20:32768"}"#, false, false, "unchanged overlap");
}

#[test]
fn loop4_r12_tui_pointer_hit_checks_physical_uncovered_lines_before_slot_division() {
    CLOCK.set(Some(Instant::now()));

    let (mut m, mut wire, reader, mut screen, _) = start_settled_contents(
        80, 9, 2,
        r#"{"t":"contentsmatches","gen":GEN,"listing":1,"start":0,"matches":[{"row":0,"path":"alpha.txt","pathBytes":"616c7068612e747874","lineNo":1,"line":"needle","operable":true},{"row":1,"path":"beta.txt","pathBytes":"626574612e747874","lineNo":2,"line":"needle","operable":true}]}"#,
        r#"{"t":"rows","gen":GEN,"listing":1,"start":0,"rows":[{"n":"alpha.txt","s":10,"source":"1:10:32768"},{"n":"beta.txt","s":20,"source":"1:20:32768"}]}"#,
    );
    m.fail("Preview failed\nMore details".into());
    let frame = paint(&mut screen, &mut m, 80, 9);
    assert!(
        frame.contains("alpha.txt") && frame.contains("beta.txt") && frame.contains("Preview failed"),
        "error={:?} frame={frame:?}",
        m.error
    );
    drain(&mut wire);

    // Row 6 is covered by error text: plain click, right-click, and Ctrl+click + dd must not touch B.
    feed_batch(&mut m, &mut wire, b"\x1b[<0;18;6M");
    assert!(m.cursor == 0 && m.drag_anchor.is_none());
    feed_batch(&mut m, &mut wire, b"\x1b[<0;18;6m\x1b[<2;18;6M\x1b[<2;18;6m");
    assert!(!m.menu && m.cursor == 0);
    feed_batch(&mut m, &mut wire, b"\x1b[<16;18;6M\x1b[<16;18;6mdd");
    assert!(m.cursor == 0 && m.selected.is_empty() && m.drag_anchor.is_none() && !m.menu && m.key_arm.is_empty());
    let sent_trash: Vec<_> = drain(&mut wire).into_iter().filter(|l| text(l, "c") == "trash").collect();
    assert!(sent_trash.is_empty(), "rejected click + dd must send zero Trash, got {sent_trash:?}");

    // Positive control 1: uncovered row 5 (B's filename line) hits B cleanly.
    feed_batch(&mut m, &mut wire, b"\x1b[<16;18;5M\x1b[<16;18;5m");
    assert_eq!((m.cursor, m.selected.iter().copied().collect::<Vec<_>>()), (1, vec![1]));

    // Positive control 2: after dismissing error and repainting, row 6 hits B cleanly.
    m.dismiss_error();
    m.cursor = 0;
    m.selected.clear();
    m.relist.input.clear_marks_paint();
    assert!(!paint(&mut screen, &mut m, 80, 9).contains("Preview failed"));
    drain(&mut wire);

    feed_batch(&mut m, &mut wire, b"\x1b[<16;18;6M\x1b[<16;18;6mdd");
    assert_eq!(m.selected.iter().copied().collect::<Vec<_>>(), vec![1]);
    let trash = drain(&mut wire).into_iter().find(|l| text(l, "c") == "trash")
        .expect("row 6 after error dismissal must hit B and trash [1]");
    assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[1]").unwrap()));
    wire::finish(wire, reader);
}

#[test]
fn loop4_r12_tui_path_prefix_and_leading_space_never_certify_row() {
    CLOCK.set(Some(Instant::now()));

    // 1. 12x6 preview on (middle=3): d/alpha.txt and d/beta.txt render "d..." (zero basename chars).
    {
        let (mut m, mut wire, reader, mut screen) = tracked_model(
            12, 6, true, 2,
            r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"d/alpha.txt","s":10,"source":"1:10:32768"},{"n":"d/beta.txt","s":20,"source":"1:20:32768"}]}"#,
        );
        m.search = "2 found".into();
        let _ = paint(&mut screen, &mut m, 12, 6);
        assert!(!screen.drawn_surface().cursor_drawn(), "path-prefix-only d... must not certify row");
        drain(&mut wire);
        feed_batch(&mut m, &mut wire, b"\x1b[<16;4;4M\x1b[<16;4;4mdd");
        assert!(m.selected.is_empty() && drain(&mut wire).iter().all(|l| text(l, "c") != "trash"));
        wire::finish(wire, reader);
    }

    // 2. 18x6 preview on (middle=6, name_width=2): leading-space names render " ..." (blank prefix only).
    {
        let (mut m, mut wire, reader, mut screen) = tracked_model(
            18, 6, true, 2,
            r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":" alpha.txt","s":10,"source":"1:10:32768"},{"n":" beta.txt","s":20,"source":"1:20:32768"}]}"#,
        );
        let _ = paint(&mut screen, &mut m, 18, 6);
        assert!(!screen.drawn_surface().cursor_drawn(), "blank-only prefix must not certify row");
        drain(&mut wire);
        feed_batch(&mut m, &mut wire, b"\x1b[<16;5;4M\x1b[<16;5;4mdd");
        assert!(m.selected.is_empty() && drain(&mut wire).iter().all(|l| text(l, "c") != "trash"));
        wire::finish(wire, reader);
    }

    // 3. Positive controls: single-character exact fit "a" and ordinary 18x6 "beta.txt" pass.
    {
        let (mut m, mut wire, reader, mut screen) = tracked_model(
            15, 6, true, 1,
            r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"a","s":10,"source":"1:10:32768"}]}"#,
        );
        let _ = paint(&mut screen, &mut m, 15, 6);
        assert!(screen.drawn_surface().cursor_drawn(), "single-char exact fit must certify row");
        drain(&mut wire);
        send(&mut m, &mut wire, [Key::character('d', ""), Key::character('d', "")]);
        let trash = drain(&mut wire).into_iter().find(|l| text(l, "c") == "trash").expect("single-char a must trash");
        assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[0]").unwrap()));
        wire::finish(wire, reader);
    }
    {
        let (mut m, mut wire, reader, mut screen) = tracked_model(
            18, 6, true, 2,
            r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"alpha.txt","s":10,"source":"1:10:32768"},{"n":"beta.txt","s":20,"source":"1:20:32768"}]}"#,
        );
        let _ = paint(&mut screen, &mut m, 18, 6);
        assert!(screen.drawn_surface().cursor_drawn());
        drain(&mut wire);
        feed_batch(&mut m, &mut wire, b"\x1b[<16;5;4M\x1b[<16;5;4mdd");
        let trash = drain(&mut wire).into_iter().find(|l| text(l, "c") == "trash").expect("ordinary 18x6 beta.txt must trash");
        assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[1]").unwrap()));
        wire::finish(wire, reader);
    }
}

#[test]
fn loop4_r12_tui_menu_applications_failure_runs_queued_delete() {
    CLOCK.set(Some(Instant::now()));

    let (mut wire, reader) = wire::echo_wire();
    let mut m = menu_model();
    (m.relist.clock, m.relist.origin) = (clock, clock());
    m.track_paint();
    m.selected.clear();
    m.cursor = 0;
    m.resize_body(render::body_height(24));
    m.columns = 80;
    if let Some(notes) = m.rows.get(&7).cloned() { m.rows.insert(0, notes); }
    m.row_sources.insert(0, "1:100:32768".into());
    let mut screen = Screen::new();
    let _ = paint(&mut screen, &mut m, 80, 24);
    drain(&mut wire);

    let map = Map::load();
    send(&mut m, &mut wire, [Key::character('m', "")]);
    assert!(!replay_keys(&mut m, &map, &mut wire).unwrap());
    let _ = paint(&mut screen, &mut m, 80, 24);
    drain(&mut wire);

    let id = m.action_id;
    receive(&mut m, &mut wire, &format!(r#"{{"t":"menuaction","op":"snapshot","id":{id},"ok":true}}"#));
    assert_eq!(m.menu_action, "menuApps");
    receive(&mut m, &mut wire, &format!(r#"{{"t":"formats","id":{id},"archive":["zip"],"providers":{{"taildrop":{{"installed":false}},"dropbox":{{"installed":false}}}}}}"#));
    drain(&mut wire);

    m.menu_view.hidden.clear();
    let delete_index = entries(&m, &map).iter()
        .position(|row| row.as_ref().is_some_and(|e| e.id == "delete"))
        .expect("delete entry offered");
    m.menu_cursor = delete_index;
    assert!(!replay_keys(&mut m, &map, &mut wire).unwrap());
    let _ = paint(&mut screen, &mut m, 80, 24);

    // Queue Delete while applications lookup is still in flight.
    send(&mut m, &mut wire, [Key::named("Return", "")]);
    assert!(m.menu && m.deletion.is_none() && m.menu_view.queued.as_deref() == Some("delete"));

    // applications ok:false is handled as an empty registry and runs the queued Delete cleanly.
    receive(&mut m, &mut wire, &format!(r#"{{"t":"menuaction","op":"applications","id":{id},"ok":false,"error":"registry unavailable"}}"#));
    assert!(!m.menu && m.menu_view.apps == Some(Vec::new()));
    let deletion = m.deletion.as_ref().expect("queued Delete must open confirmation card");
    assert!(!deletion.destructive, "Delete card must open Cancel-focused");
    assert_eq!(sent(&drain(&mut wire), "menuaction", "snapshot").len(), 1);

    // Marked menu open skips O(S) menu_target capture and still authorizes via marks_are_painted().
    (m.deletion, m.menu_action) = (None, String::new());
    let _ = paint(&mut screen, &mut m, 80, 24);
    send(&mut m, &mut wire, [Key::character('v', "")]);
    let _ = paint(&mut screen, &mut m, 80, 24);
    send(&mut m, &mut wire, [Key::character('m', "")]);
    assert!(m.relist.input.take_menu_target().is_none(), "marked menu open must not clone ArmTargets::Marked");
    let id2 = m.action_id;
    receive(&mut m, &mut wire, &format!(r#"{{"t":"menuaction","op":"snapshot","id":{id2},"ok":true}}"#));
    receive(&mut m, &mut wire, &format!(r#"{{"t":"formats","id":{id2},"archive":["zip"],"providers":{{"taildrop":{{"installed":false}},"dropbox":{{"installed":false}}}}}}"#));
    receive(&mut m, &mut wire, &format!(r#"{{"t":"menuaction","op":"applications","id":{id2},"ok":true,"applications":[]}}"#));
    m.menu_view.hidden.clear();
    m.menu_cursor = entries(&m, &map).iter().position(|r| r.as_ref().is_some_and(|e| e.id == "delete")).unwrap();
    let _ = paint(&mut screen, &mut m, 80, 24);
    drain(&mut wire);
    send(&mut m, &mut wire, [Key::named("Return", "")]);
    assert!(m.deletion.as_ref().is_some_and(|d| !d.destructive));
    assert_eq!(sent(&drain(&mut wire), "menuaction", "snapshot").len(), 1);
    wire::finish(wire, reader);
}
