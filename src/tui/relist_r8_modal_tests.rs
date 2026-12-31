use super::{
    clock,
    r6::{draw_frame, receive, send},
    CLOCK,
};
use crate::jsondoc::Json;
use crate::tui::{
    action_key_tests::{drain, listing},
    hold::Hold,
    input::Key,
    keymap::Map,
    model::Model,
    relist::replay_keys,
    render::{self, Screen},
    wire::{self, count, text},
};
use std::{path::PathBuf, time::Instant};

fn setup_notes_with_clipboard() -> (
    Model,
    wire::Wire,
    std::thread::JoinHandle<()>,
    Screen,
    Hold,
    Instant,
) {
    let (mut wire, reader) = wire::echo_wire();
    let mut m = Model::new(PathBuf::from("/w"), &Json::Null);
    (m.relist.clock, m.relist.origin) = (clock, clock());
    m.track_paint();
    m.preview_visible = false;
    m.resize_body(render::body_height(24));
    m.columns = 80;
    m.clipboard = vec!["/other/notes.txt".into()];
    let mut hold = Hold::new();
    let mut screen = Screen::new();
    let started = clock();

    m.open(PathBuf::from("/w"), &mut wire).unwrap();
    receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":1,"n":1}"#);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"notes.txt","d":false,"s":10,"p":33188,"m":1700000000,"source":"1:10:32768"}]}"#,
    );
    receive(&mut m, &mut wire, r#"{"t":"peeked","path":"/","rows":[{"n":"w","d":true}]}"#);
    hold.sync(&m, clock());
    hold.mark_painted();
    m.held = hold.hold(&m, clock(), started);
    assert!(!m.held);
    let painted = draw_frame(&mut screen, &m, 80, 24);
    assert!(painted.contains("notes.txt"));
    m.note_painted_surface(screen.drawn_surface());
    drain(&mut wire);
    (m, wire, reader, screen, hold, started)
}

#[test]
fn loop4_r8_tui_live_paste_question_beats_queued_editor_and_replay() {
    CLOCK.set(Some(Instant::now()));

    // 1. p, F5, r batch -> collisions arrives -> 80x4 + Escape cancels immediately, zero transfer.
    {
        let (mut m, mut wire, reader, mut screen, mut hold, started) = setup_notes_with_clipboard();

        send(
            &mut m,
            &mut wire,
            [
                Key::character('p', ""),
                Key::named("F5", ""),
                Key::character('r', ""),
            ],
        );
        let sent = drain(&mut wire);
        let ask = sent
            .iter()
            .find(|line| text(line, "c") == "collisions")
            .expect("paste sends collisions request");
        let id = count(ask, "id");
        assert!(m.pending.is_some());

        // Deliver matching one-name collisions reply before listed lands.
        receive(
            &mut m,
            &mut wire,
            &format!(
                r#"{{"t":"collisions","id":{id},"total":1,"names":[{{"n":"notes.txt","d":false,"i":"text-plain"}}],"mergeable":false}}"#
            ),
        );
        drain(&mut wire);
        assert!(m.prompts.question.is_some());

        // Draw 80x4 notice and press Escape: question must disappear immediately.
        m.resize_body(render::body_height(4));
        m.columns = 80;
        let _ = draw_frame(&mut screen, &m, 80, 4);
        m.note_painted_surface(screen.drawn_surface());

        send(&mut m, &mut wire, [Key::named("Escape", "")]);
        assert!(
            m.prompts.question.is_none(),
            "live paste question must take Escape ahead of queued Rename editor"
        );
        assert!(
            drain(&mut wire).iter().all(|line| text(line, "c") != "transfer"),
            "Escape cancelling paste question must send zero transfer"
        );

        // Resize back to 80x24, settle listed/rows/peek, and replay: zero transfer, no editor.
        m.resize_body(render::body_height(24));
        m.columns = 80;
        receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":2,"n":1}"#);
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"notes.txt","d":false,"s":10,"p":33188,"m":1700000000,"source":"1:10:32768"}]}"#,
        );
        receive(&mut m, &mut wire, r#"{"t":"peeked","path":"/","rows":[{"n":"w","d":true}]}"#);
        hold.sync(&m, clock());
        m.held = hold.hold(&m, clock(), started);
        assert!(!m.held && m.restore_path.is_none());
        let _ = replay_keys(&mut m, &Map::load(), &mut wire).unwrap();
        assert!(
            drain(&mut wire).iter().all(|line| text(line, "c") != "transfer"),
            "settling after Escape must send zero transfer"
        );
        assert!(m.editor.is_none());
        wire::finish(wire, reader);
    }

    // 2. Same p, F5, r batch WITHOUT Escape: painted question must not accept queued r on replay;
    //    only a fresh direct r on the painted question sends one Replace.
    {
        let (mut m, mut wire, reader, mut screen, mut hold, started) = setup_notes_with_clipboard();

        send(
            &mut m,
            &mut wire,
            [
                Key::character('p', ""),
                Key::named("F5", ""),
                Key::character('r', ""),
            ],
        );
        let sent = drain(&mut wire);
        let ask = sent
            .iter()
            .find(|line| text(line, "c") == "collisions")
            .expect("paste sends collisions request");
        let id = count(ask, "id");

        receive(
            &mut m,
            &mut wire,
            &format!(
                r#"{{"t":"collisions","id":{id},"total":1,"names":[{{"n":"notes.txt","d":false,"i":"text-plain"}}],"mergeable":false}}"#
            ),
        );
        drain(&mut wire);
        assert!(m.prompts.question.is_some());

        // Paint the paste question at 80x24 while listed is still pending.
        let drawn = draw_frame(&mut screen, &m, 80, 24);
        assert!(drawn.contains("notes.txt"));
        m.note_painted_surface(screen.drawn_surface());

        // Land listed, same row & source at 0, and peeked; resume replay with no new key.
        receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":2,"n":1}"#);
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"notes.txt","d":false,"s":10,"p":33188,"m":1700000000,"source":"1:10:32768"}]}"#,
        );
        receive(&mut m, &mut wire, r#"{"t":"peeked","path":"/","rows":[{"n":"w","d":true}]}"#);
        hold.sync(&m, clock());
        m.held = hold.hold(&m, clock(), started);
        assert!(!m.held && m.restore_path.is_none());
        drain(&mut wire);

        let _ = replay_keys(&mut m, &Map::load(), &mut wire).unwrap();
        assert!(
            drain(&mut wire).iter().all(|line| text(line, "c") != "transfer"),
            "buffered pre-dialog r must never confirm Replace on a newly arrived paste question"
        );
        assert!(
            m.prompts.question.is_some(),
            "paste question must remain open for a fresh operator key"
        );

        // Repaint and send a fresh direct r: sends exactly one Replace transfer.
        let _ = draw_frame(&mut screen, &m, 80, 24);
        m.note_painted_surface(screen.drawn_surface());
        send(&mut m, &mut wire, [Key::character('r', "")]);
        let transfers: Vec<_> = drain(&mut wire)
            .into_iter()
            .filter(|line| text(line, "c") == "transfer")
            .collect();
        assert_eq!(transfers.len(), 1);
        assert_eq!(
            (
                text(&transfers[0], "collide"),
                count(&transfers[0], "collideId"),
            ),
            ("replace", id)
        );
        assert!(m.prompts.question.is_none());
        wire::finish(wire, reader);
    }

    // 3. Delayed collisions reply arriving during JumpWait::AwaitingReply with trailing / or ;:
    //    Escape cancels the paste question immediately on that press, then next Escape closes Jump.
    for opener in ['/', ';'] {
        let (mut wire, reader) = wire::echo_wire();
        let mut m = listing(&mut wire, "default");
        m.clipboard = vec!["/other/alpha-1.txt".into()];
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"rows","start":0,"rows":[{"n":"alpha-1.txt"},{"n":"b.txt"},{"n":"alpha-2.txt"}]}"#,
        );
        drain(&mut wire);

        // Start a paste whose collisions reply will arrive while awaiting Jump with trailing opener.
        send(&mut m, &mut wire, [Key::character('p', "")]);
        let paste_ask = drain(&mut wire)
            .into_iter()
            .find(|line| text(line, "c") == "collisions")
            .expect("paste sends collisions");
        let id = count(&paste_ask, "id");

        m.refresh(&mut wire).unwrap();
        send(
            &mut m,
            &mut wire,
            [
                Key::character(';', ""),
                Key::character('a', ""),
                Key::named("Return", ""),
                Key::character('N', "shift"),
                Key::character('n', ""),
                Key::character(opener, ""),
            ],
        );
        drain(&mut wire);
        receive(&mut m, &mut wire, r#"{"t":"listed","path":"/listing","listing":2,"n":3}"#);
        receive(
            &mut m,
            &mut wire,
            r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"alpha-1.txt"},{"n":"b.txt"},{"n":"alpha-2.txt"}]}"#,
        );
        drain(&mut wire);
        assert!(replay_keys(&mut m, &Map::load(), &mut wire).unwrap());
        assert!(m.fuzzy_jump.holds() && m.editor.is_none());
        drain(&mut wire);

        // Delayed collisions reply opens paste_question while Jump awaits reply with queued opener.
        receive(
            &mut m,
            &mut wire,
            &format!(
                r#"{{"t":"collisions","id":{id},"total":1,"names":[{{"n":"alpha-1.txt","d":false,"i":"text-plain"}}],"mergeable":false}}"#
            ),
        );
        drain(&mut wire);
        assert!(m.prompts.question.is_some());

        // First Escape immediately cancels paste_question on that press.
        send(&mut m, &mut wire, [Key::named("Escape", "")]);
        assert!(
            m.prompts.question.is_none(),
            "opener={opener}: Escape must immediately cancel paste question ahead of queued editor"
        );
        assert!(drain(&mut wire).iter().all(|line| text(line, "c") != "transfer"));

        // Second Escape cancels awaiting Jump cleanly.
        send(&mut m, &mut wire, [Key::named("Escape", "")]);
        assert!(
            !m.fuzzy_jump.holds(),
            "opener={opener}: second Escape cancels awaiting Jump"
        );
        assert!(m.editor.is_none());
        wire::finish(wire, reader);
    }
}
