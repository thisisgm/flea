use super::{
    r12::{feed_batch, paint, start_settled_contents, tracked_model},
    r6::{receive, send},
    CLOCK,
};
use crate::jsondoc;
use crate::tui::{
    action_key_tests::drain,
    actions,
    detail,
    input::Key,
    keymap::Map,
    relist::replay_keys,
    wire::{self, count, text},
};
use std::{path::{Path, PathBuf}, time::Instant};

#[test]
fn loop4_r13_tui_rejected_error_covered_press_withholds_dd_for_cursor_and_marks() {
    CLOCK.set(Some(Instant::now()));

    // 1. Unmarked cursor A: rejected Ctrl+click on error-covered row 6 + release + dd sends zero Trash.
    {
        let (mut m, mut wire, reader, mut screen, _) = start_settled_contents(
            80, 9, 2,
            r#"{"t":"contentsmatches","gen":GEN,"listing":1,"start":0,"matches":[{"row":0,"path":"alpha.txt","pathBytes":"616c7068612e747874","lineNo":1,"line":"needle","operable":true},{"row":1,"path":"beta.txt","pathBytes":"626574612e747874","lineNo":2,"line":"needle","operable":true}]}"#,
            r#"{"t":"rows","gen":GEN,"listing":1,"start":0,"rows":[{"n":"alpha.txt","s":10,"source":"1:10:32768"},{"n":"beta.txt","s":20,"source":"1:20:32768"}]}"#,
        );
        m.fail("Preview failed\nMore details".into());
        let frame = paint(&mut screen, &mut m, 80, 9);
        assert!(frame.contains("alpha.txt") && frame.contains("beta.txt") && frame.contains("Preview failed"));
        drain(&mut wire);

        feed_batch(&mut m, &mut wire, b"\x1b[<16;18;6M\x1b[<16;18;6mdd");
        assert!(m.cursor == 0 && m.selected.is_empty() && m.key_arm.is_empty());
        assert!(drain(&mut wire).iter().all(|l| text(l, "c") != "trash"), "rejected click + dd must send zero Trash");

        // Same-batch row actions and file-menu target capture stay withheld until a fresh frame or valid choice.
        actions::act(&mut m, "deletePermanently", &mut wire).unwrap();
        actions::act(&mut m, "rename", &mut wire).unwrap();
        actions::act(&mut m, "editFile", &mut wire).unwrap();
        assert!(m.deletion.is_none() && m.editor.is_none() && m.edit_file.is_none());
        send(&mut m, &mut wire, [Key::character('m', "")]);
        assert!(m.relist.input.take_menu_target().is_none(), "rejected press must withhold menu target proof");
        send(&mut m, &mut wire, [Key::named("Escape", "")]);
        assert!(!m.menu);
        drain(&mut wire);

        // Positive control 1: uncovered row 5 click hits B immediately right after a rejected row 6 press.
        feed_batch(&mut m, &mut wire, b"\x1b[<16;18;6M\x1b[<16;18;6m");
        feed_batch(&mut m, &mut wire, b"\x1b[<16;18;5M\x1b[<16;18;5mdd");
        assert_eq!((m.cursor, m.selected.iter().copied().collect::<Vec<_>>()), (1, vec![1]));
        let trash = drain(&mut wire).into_iter().find(|l| text(l, "c") == "trash")
            .expect("uncovered row 5 click after rejected row 6 click must hit B and trash [1]");
        assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[1]").unwrap()));

        // Positive control 2: fresh byte-identical draw_frame + note_painted_surface clears the miss with 0 probes.
        m.cursor = 0;
        m.selected.clear();
        m.relist.input.clear_marks_paint();
        let _ = paint(&mut screen, &mut m, 80, 9);
        drain(&mut wire);

        feed_batch(&mut m, &mut wire, b"\x1b[<16;18;6M\x1b[<16;18;6m");
        let _ = m.relist.input.take_unseen_probes();
        let _ = paint(&mut screen, &mut m, 80, 9);
        assert_eq!(m.relist.input.take_unseen_probes(), (0, 0));
        send(&mut m, &mut wire, [Key::character('d', ""), Key::character('d', "")]);
        let trash = drain(&mut wire).into_iter().find(|l| text(l, "c") == "trash")
            .expect("fresh paint followed by keyboard-only dd must trash A [0]");
        assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[0]").unwrap()));

        // Positive control 3: dismissing error and repainting makes row 6 hit B cleanly.
        m.dismiss_error();
        assert!(!paint(&mut screen, &mut m, 80, 9).contains("Preview failed"));
        drain(&mut wire);

        feed_batch(&mut m, &mut wire, b"\x1b[<16;18;6M\x1b[<16;18;6mdd");
        let trash = drain(&mut wire).into_iter().find(|l| text(l, "c") == "trash")
            .expect("row 6 after error dismissal and repaint must hit B and trash [1]");
        assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[1]").unwrap()));
        wire::finish(wire, reader);
    }

    // 2. Pre-existing marked selection: error-covered miss + dd sends zero Trash, zero arm, marks unchanged.
    {
        let (mut m, mut wire, reader, mut screen, _) = start_settled_contents(
            80, 9, 2,
            r#"{"t":"contentsmatches","gen":GEN,"listing":1,"start":0,"matches":[{"row":0,"path":"alpha.txt","pathBytes":"616c7068612e747874","lineNo":1,"line":"needle","operable":true},{"row":1,"path":"beta.txt","pathBytes":"626574612e747874","lineNo":2,"line":"needle","operable":true}]}"#,
            r#"{"t":"rows","gen":GEN,"listing":1,"start":0,"rows":[{"n":"alpha.txt","s":10,"source":"1:10:32768"},{"n":"beta.txt","s":20,"source":"1:20:32768"}]}"#,
        );
        m.fail("Preview failed\nMore details".into());
        let _ = paint(&mut screen, &mut m, 80, 9);
        send(&mut m, &mut wire, [Key::character('v', "")]);
        assert_eq!(m.selected.iter().copied().collect::<Vec<_>>(), vec![0]);
        let _ = paint(&mut screen, &mut m, 80, 9);
        drain(&mut wire);

        feed_batch(&mut m, &mut wire, b"\x1b[<16;18;6M\x1b[<16;18;6mdd");
        assert!(m.key_arm.is_empty(), "rejected click + dd with marks must leave no pending arm");
        assert_eq!(m.selected.iter().copied().collect::<Vec<_>>(), vec![0], "marks must remain unchanged");
        assert!(
            drain(&mut wire).iter().all(|l| text(l, "c") != "trash"),
            "rejected click + dd with pre-existing marks must send zero Trash"
        );

        // Fresh byte-identical publication restores keyboard-only dd on the marked selection with 0 probes.
        let _ = m.relist.input.take_unseen_probes();
        let _ = paint(&mut screen, &mut m, 80, 9);
        assert_eq!(m.relist.input.take_unseen_probes(), (0, 0));
        send(&mut m, &mut wire, [Key::character('d', ""), Key::character('d', "")]);
        let trash = drain(&mut wire).into_iter().find(|l| text(l, "c") == "trash")
            .expect("fresh paint must allow keyboard-only dd on marked [0]");
        assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[0]").unwrap()));
        wire::finish(wire, reader);
    }
}

#[test]
fn loop4_r13_tui_rejected_owner_hidden_press_withholds_dd_and_recovers() {
    CLOCK.set(Some(Instant::now()));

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

    // 1. A still visible, B hidden by owner reply: Ctrl+click on B + release + dd sends zero Trash and no arm.
    feed_batch(&mut m, &mut wire, b"\x1b[<16;8;4M\x1b[<16;8;4mdd");
    assert!(m.cursor == 0 && m.selected.is_empty() && m.key_arm.is_empty());
    assert!(
        drain(&mut wire).iter().all(|l| text(l, "c") != "trash"),
        "owner-hidden Ctrl+click on B + dd must send zero Trash"
    );

    // 2. Pre-armed d followed by rejected press + d sends zero Trash and clears the arm.
    let _ = paint(&mut screen, &mut m, 30, 6);
    send(&mut m, &mut wire, [Key::character('d', "")]);
    assert_eq!(m.key_arm, "trashArm");
    feed_batch(&mut m, &mut wire, b"\x1b[<16;8;4M\x1b[<16;8;4md");
    assert!(m.key_arm.is_empty());
    assert!(drain(&mut wire).iter().all(|l| text(l, "c") != "trash"));

    // 3. Positive control: valid Ctrl+click on visible row A (8, 3) immediately clears the miss and trashes [0].
    feed_batch(&mut m, &mut wire, b"\x1b[<16;8;3M\x1b[<16;8;3mdd");
    assert_eq!(m.selected.iter().copied().collect::<Vec<_>>(), vec![0]);
    let trash = drain(&mut wire).into_iter().find(|l| text(l, "c") == "trash")
        .expect("valid click on visible A after rejected click on B must trash [0]");
    assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[0]").unwrap()));

    // 4. Positive control: fresh publication after rejected press allows keyboard-only dd on A with 0 probes.
    m.selected.clear();
    m.relist.input.clear_marks_paint();
    let _ = paint(&mut screen, &mut m, 30, 6);
    drain(&mut wire);
    feed_batch(&mut m, &mut wire, b"\x1b[<16;8;4M\x1b[<16;8;4m");
    let _ = m.relist.input.take_unseen_probes();
    let _ = paint(&mut screen, &mut m, 30, 6);
    assert_eq!(m.relist.input.take_unseen_probes(), (0, 0));
    send(&mut m, &mut wire, [Key::character('d', ""), Key::character('d', "")]);
    let trash = drain(&mut wire).into_iter().find(|l| text(l, "c") == "trash")
        .expect("fresh publication after owner-hidden miss must allow keyboard-only dd on A");
    assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[0]").unwrap()));

    // 5. Positive control: explicit keyboard selection toggle (v) clears the miss and authorizes dd on marked A.
    feed_batch(&mut m, &mut wire, b"\x1b[<16;8;4M\x1b[<16;8;4m");
    send(&mut m, &mut wire, [Key::character('v', ""), Key::character('d', ""), Key::character('d', "")]);
    let trash = drain(&mut wire).into_iter().find(|l| text(l, "c") == "trash")
        .expect("explicit keyboard mark toggle after miss must authorize dd on [0]");
    assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[0]").unwrap()));
    wire::finish(wire, reader);
}

fn setup_outstanding_locate_error() -> (
    crate::tui::model::Model,
    wire::Wire,
    std::thread::JoinHandle<()>,
    crate::tui::render::Screen,
) {
    let (mut m, mut wire, reader, mut screen) = tracked_model(
        80,
        7,
        false,
        1,
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"old.txt","s":10,"source":"1:10:32768"}]}"#,
    );
    assert!(paint(&mut screen, &mut m, 80, 7).contains("old.txt"));
    drain(&mut wire);

    m.refresh(&mut wire).unwrap();
    drain(&mut wire);
    receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":2,"n":2}"#);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"alpha.txt","s":10,"source":"1:11:32768"},{"n":"beta.txt","s":20,"source":"1:12:32768"}]}"#,
    );
    receive(&mut m, &mut wire, r#"{"t":"peeked","path":"/","rows":[{"n":"w","d":true}]}"#);
    m.fail("Preview failed\nMore details".into());
    let _ = replay_keys(&mut m, &Map::load(), &mut wire).unwrap();
    let frame = paint(&mut screen, &mut m, 80, 7);
    assert!(m.relist.input.is_active());
    assert_eq!(m.restore_path.as_deref(), Some(Path::new("/w/old.txt")));
    assert!(
        frame.contains("alpha.txt")
            && !frame.contains("beta.txt")
            && frame.contains("Preview failed")
    );
    assert!(!m.error_rows(80, m.height).is_empty());
    drain(&mut wire);
    (m, wire, reader, screen)
}

#[test]
fn loop4_r14_tui_escape_during_locate_preserves_rejected_press_for_dd() {
    CLOCK.set(Some(Instant::now()));

    // 1. Active refresh with unanswered locate: Ctrl+click covered line 4 + release + Escape + dd.
    {
        let (mut m, mut wire, reader, mut screen) = setup_outstanding_locate_error();
        feed_batch(&mut m, &mut wire, b"\x1b[<16;18;4M\x1b[<16;18;4m\x1b[27udd");
        assert!(m.error_rows(80, m.height).is_empty() && m.error.is_empty());
        assert!(m.key_arm.is_empty(), "Escape during locate + dd must leave no pending arm");
        let sent_trash: Vec<_> = drain(&mut wire)
            .into_iter()
            .filter(|l| text(l, "c") == "trash")
            .collect();
        assert!(
            sent_trash.is_empty(),
            "Escape during locate must preserve rejected press and send zero Trash, got {sent_trash:?}"
        );

        // Positive control: fresh settled visible paint clears rejection with 0 unchanged-frame probes; dd sends [0].
        assert!(!paint(&mut screen, &mut m, 80, 7).contains("Preview failed"));
        let _ = m.relist.input.take_unseen_probes();
        let _ = paint(&mut screen, &mut m, 80, 7);
        assert_eq!(m.relist.input.take_unseen_probes(), (0, 0));
        drain(&mut wire);
        send(&mut m, &mut wire, [Key::character('d', ""), Key::character('d', "")]);
        let trash = drain(&mut wire)
            .into_iter()
            .find(|l| text(l, "c") == "trash")
            .expect("fresh settled visible paint followed by keyboard dd must trash [0]");
        assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[0]").unwrap()));

        // Verify !same_folder Model::open still clears PointerTarget::Rejected immediately.
        m.fail("Preview failed\nMore details".into());
        let _ = paint(&mut screen, &mut m, 80, 7);
        drain(&mut wire);
        feed_batch(&mut m, &mut wire, b"\x1b[<16;18;4M\x1b[<16;18;4m");
        assert!(!m.relist.input.can_arm_direct(&m, "trashArm"));
        m.open(PathBuf::from("/other"), &mut wire).unwrap();
        assert!(
            m.relist.input.can_arm_direct(&m, "trashArm"),
            "different-folder Model::open must clear PointerTarget::Rejected"
        );
        receive(&mut m, &mut wire, r#"{"t":"listed","path":"/other","listing":3,"n":1}"#);
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"rows","listing":3,"start":0,"rows":[{"n":"gamma.txt","s":5,"source":"1:30:32768"}]}"#,
        );
        receive(&mut m, &mut wire, r#"{"t":"peeked","path":"/","rows":[{"n":"other","d":true}]}"#);
        assert!(paint(&mut screen, &mut m, 80, 7).contains("gamma.txt"));
        drain(&mut wire);
        send(&mut m, &mut wire, [Key::character('d', ""), Key::character('d', "")]);
        let trash = drain(&mut wire)
            .into_iter()
            .find(|l| text(l, "c") == "trash")
            .expect("different-folder open + paint + dd must trash [0]");
        assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[0]").unwrap()));
        wire::finish(wire, reader);
    }

    // 2. Same batch without an active refresh: error dismissed, zero arm, zero Trash.
    {
        let (mut m, mut wire, reader, mut screen) = tracked_model(
            80,
            7,
            false,
            2,
            r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"alpha.txt","s":10,"source":"1:11:32768"},{"n":"beta.txt","s":20,"source":"1:12:32768"}]}"#,
        );
        m.fail("Preview failed\nMore details".into());
        let frame = paint(&mut screen, &mut m, 80, 7);
        assert!(!m.relist.input.is_active() && m.restore_path.is_none());
        assert!(frame.contains("alpha.txt") && !frame.contains("beta.txt"));
        drain(&mut wire);

        feed_batch(&mut m, &mut wire, b"\x1b[<16;18;4M\x1b[<16;18;4m\x1b[27udd");
        assert!(m.error_rows(80, m.height).is_empty() && m.error.is_empty());
        assert!(m.key_arm.is_empty());
        assert!(drain(&mut wire).iter().all(|l| text(l, "c") != "trash"));
        wire::finish(wire, reader);
    }
}

#[test]
fn loop4_r14_tui_escape_during_locate_preserves_rejected_press_for_single_d() {
    CLOCK.set(Some(Instant::now()));

    // 1. Active refresh with unanswered locate: Ctrl+click covered line 4 + release + Escape + single d.
    {
        let (mut m, mut wire, reader, _screen) = setup_outstanding_locate_error();
        feed_batch(&mut m, &mut wire, b"\x1b[<16;18;4M\x1b[<16;18;4m\x1b[27ud");
        assert!(m.error_rows(80, m.height).is_empty() && m.error.is_empty());
        assert!(
            m.key_arm.is_empty(),
            "Escape during locate + single d must not leave trashArm pending, got {:?}",
            m.key_arm
        );
        assert!(drain(&mut wire).iter().all(|l| text(l, "c") != "trash"));
        wire::finish(wire, reader);
    }

    // 2. Same single-d batch without an active refresh: error dismissed, no pending arm, zero Trash.
    {
        let (mut m, mut wire, reader, mut screen) = tracked_model(
            80,
            7,
            false,
            2,
            r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"alpha.txt","s":10,"source":"1:11:32768"},{"n":"beta.txt","s":20,"source":"1:12:32768"}]}"#,
        );
        m.fail("Preview failed\nMore details".into());
        let _ = paint(&mut screen, &mut m, 80, 7);
        assert!(!m.relist.input.is_active() && m.restore_path.is_none());
        drain(&mut wire);

        feed_batch(&mut m, &mut wire, b"\x1b[<16;18;4M\x1b[<16;18;4m\x1b[27ud");
        assert!(m.error_rows(80, m.height).is_empty() && m.error.is_empty());
        assert!(m.key_arm.is_empty());
        assert!(drain(&mut wire).iter().all(|l| text(l, "c") != "trash"));
        wire::finish(wire, reader);
    }
}
