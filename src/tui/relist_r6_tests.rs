use super::{advance, clock, fixture::OwnedFixture, CLOCK};
use crate::jsondoc::{self, Json};
use crate::tui::{
    action_key_tests::drain,
    actions,
    hold::Hold,
    input::Key,
    keymap::Map,
    model::Model,
    relist::replay_keys,
    render::{self, Screen, TerminalSize},
    theme::Theme,
    wire::{self, count, text, Wire},
};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub(super) fn receive(model: &mut Model, wire: &mut Wire, line: &str) {
    model.receive(jsondoc::parse(line).unwrap(), wire).unwrap();
}

pub(super) fn send(model: &mut Model, wire: &mut Wire, keys: impl IntoIterator<Item = Key>) {
    let map = Map::load();
    for key in keys {
        actions::key(model, &key, &map, wire).unwrap();
    }
}

fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for next in chars.by_ref() {
                if ('@'..='~').contains(&next) {
                    break;
                }
            }
            continue;
        }
        out.push(ch);
    }
    out
}

pub(super) fn draw_frame(screen: &mut Screen, model: &Model, columns: usize, lines: usize) -> String {
    let theme = Theme::from_text("");
    let map = Map::load();
    let mut out = Vec::new();
    let _ = screen
        .draw_to(
            model,
            &theme,
            &map,
            TerminalSize { columns, lines },
            Duration::ZERO,
            clock(),
            &mut out,
        )
        .unwrap();
    strip_ansi(&String::from_utf8(out).unwrap())
}

fn setup_filter_wait_with_painted_report_a(
    dir: &Path,
    wire: &mut Wire,
) -> (Model, Hold, Screen, usize) {
    let dir_s = dir.to_string_lossy().into_owned();
    let parent_s = dir.parent().unwrap().to_string_lossy().into_owned();
    let mut m = Model::new(dir.to_path_buf(), &Json::Null);
    (m.relist.clock, m.relist.origin) = (clock, clock());
    m.track_paint();
    m.resize_body(render::body_height(24));
    m.columns = 80;
    let mut hold = Hold::new();
    let mut screen = Screen::new();
    let started = clock();

    m.open(dir.to_path_buf(), wire).unwrap();
    receive(&mut m, wire, &format!(r#"{{"t":"listed","path":"{dir_s}","listing":1,"n":1}}"#));
    receive(
        &mut m,
        wire,
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"report-z","d":false,"s":10,"p":33188,"m":1700000000,"source":"1:10:32768"}]}"#,
    );
    receive(&mut m, wire, &format!(r#"{{"t":"peeked","path":"{parent_s}","rows":[]}}"#));
    hold.sync(&m, clock());
    hold.mark_painted();
    m.held = hold.hold(&m, clock(), started);
    assert!(!m.held);
    drain(wire);

    // Accept filter "rep" with Down and paint report-z.
    send(
        &mut m,
        wire,
        [
            Key::character('/', ""),
            Key::character('r', ""),
            Key::character('e', ""),
            Key::character('p', ""),
            Key::named("Down", ""),
        ],
    );
    let ask1 = drain(wire)
        .into_iter()
        .rev()
        .find(|line| text(line, "c") == "filter")
        .expect("initial filter request sent");
    receive(
        &mut m,
        wire,
        &format!(
            r#"{{"t":"filtered","id":{},"query":"rep","n":1,"rows":[0],"listing":1}}"#,
            count(&ask1, "id")
        ),
    );
    assert!(m.editor.is_none());
    assert_eq!(m.filter, "rep");
    let frame1 = draw_frame(&mut screen, &m, 80, 24);
    assert!(frame1.contains("report-z"), "initial frame must paint report-z");
    m.note_painted_surface(screen.drawn_surface());
    drain(wire);

    // Refresh after 50 earlier names arrive: deliver listed, initial window with report-a,
    // and peeked while delaying both filtered and located.
    m.refresh(wire).unwrap();
    hold.sync(&m, clock());
    drain(wire);

    receive(&mut m, wire, &format!(r#"{{"t":"listed","path":"{dir_s}","listing":2,"n":51}}"#));
    let ask2 = drain(wire)
        .into_iter()
        .rev()
        .find(|line| text(line, "c") == "filter")
        .expect("refresh filter request sent");
    receive(
        &mut m,
        wire,
        r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"report-a","d":false,"s":10,"p":33188,"m":1700000000,"source":"1:1:32768"}]}"#,
    );
    receive(&mut m, wire, &format!(r#"{{"t":"peeked","path":"{parent_s}","rows":[]}}"#));
    hold.sync(&m, clock());
    m.held = hold.hold(&m, clock(), started);
    assert!(!m.held, "hold releases once initial window and peek arrive");
    assert!(m.name_filter.waiting, "filter answer is still delayed");

    let frame2 = draw_frame(&mut screen, &m, 80, 24);
    assert!(frame2.contains("report-a"), "filter wait frame must highlight report-a");
    assert!(!frame2.contains("report-z"), "report-z is absent from the initial window");
    m.note_painted_surface(screen.drawn_surface());

    (m, hold, screen, count(&ask2, "id"))
}

fn settle_filter_wait(
    m: &mut Model,
    wire: &mut Wire,
    dir: &Path,
    ask_id: usize,
    filtered_first: bool,
) {
    let dir_s = dir.to_string_lossy().into_owned();
    let z_s = dir.join("report-z").to_string_lossy().into_owned();
    let filtered_msg = format!(
        r#"{{"t":"filtered","id":{ask_id},"query":"rep","n":51,"rows":[0,50],"listing":2}}"#
    );
    let located_msg = format!(
        r#"{{"t":"located","directory":"{dir_s}","path":"{z_s}","index":50}}"#
    );
    if filtered_first {
        receive(m, wire, &filtered_msg);
        receive(m, wire, &located_msg);
    } else {
        receive(m, wire, &located_msg);
        receive(m, wire, &filtered_msg);
    }
    receive(
        m,
        wire,
        r#"{"t":"rows","listing":2,"start":50,"rows":[{"n":"report-z","d":false,"s":10,"p":33188,"m":1700000000,"source":"1:10:32768"}]}"#,
    );
    assert_eq!(m.cursor, 50, "filtered_first={filtered_first}: cursor restored to report-z");
    drain(wire);
}

#[test]
fn loop4_r6_tui_filter_wait_reads_latest_painted_row_and_clear_drops_fallback() {
    CLOCK.set(Some(Instant::now()));

    // 1. Both reply orders with d: must capture painted report-a, never stale report-z.
    for filtered_first in [true, false] {
        let (mut wire, reader) = wire::echo_wire();
        let dir = PathBuf::from("/w");
        let (mut m, _hold, _screen, ask_id) =
            setup_filter_wait_with_painted_report_a(&dir, &mut wire);

        send(&mut m, &mut wire, [Key::character('d', "")]);
        drain(&mut wire);
        settle_filter_wait(&mut m, &mut wire, &dir, ask_id, filtered_first);

        let _ = replay_keys(&mut m, &Map::load(), &mut wire).unwrap();
        assert!(
            m.key_arm.is_empty(),
            "filtered_first={filtered_first}: d pressed on painted report-a must never arm report-z"
        );
        drain(&mut wire);

        advance(200);
        send(&mut m, &mut wire, [Key::character('d', "")]);
        assert!(
            drain(&mut wire).iter().all(|line| text(line, "c") != "trash"),
            "filtered_first={filtered_first}: direct d 200ms later must not trash report-z"
        );
        wire::finish(wire, reader);
    }

    // 2. Both reply orders with F2: Rename editor must never open for report-z.
    for filtered_first in [true, false] {
        let tag = if filtered_first { "r6-filter-f2-a" } else { "r6-filter-f2-b" };
        let fixture = OwnedFixture::new(tag);
        let dir = fixture.root().to_path_buf();
        let _a = fixture.write_file("report-a", b"a");
        let _z = fixture.write_file("report-z", b"z");

        let (mut wire, reader) = wire::echo_wire();
        let (mut m, _hold, _screen, ask_id) =
            setup_filter_wait_with_painted_report_a(&dir, &mut wire);

        send(&mut m, &mut wire, [Key::named("F2", "")]);
        drain(&mut wire);
        settle_filter_wait(&mut m, &mut wire, &dir, ask_id, filtered_first);

        let _ = replay_keys(&mut m, &Map::load(), &mut wire).unwrap();
        assert!(
            m.editor.is_none(),
            "filtered_first={filtered_first}: F2 pressed on painted report-a must not open Rename on report-z"
        );
        wire::finish(wire, reader);
    }

    // 3. frame.clear() + clear_painted() while pending drops any stale fallback snapshot.
    let (mut wire, reader) = wire::echo_wire();
    let mut m = Model::new(PathBuf::from("/w"), &Json::Null);
    (m.relist.clock, m.relist.origin) = (clock, clock());
    m.track_paint();
    m.resize_body(render::body_height(24));
    m.columns = 80;
    let mut hold = Hold::new();
    let mut screen = Screen::new();
    let started = clock();
    m.open(PathBuf::from("/w"), &mut wire).unwrap();
    receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":1,"n":1}"#);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"report-z","source":"1:10:32768"}]}"#,
    );
    receive(&mut m, &mut wire, r#"{"t":"peeked","path":"/","rows":[{"n":"w","d":true}]}"#);
    hold.sync(&m, clock());
    hold.mark_painted();
    m.held = hold.hold(&m, clock(), started);
    let _ = draw_frame(&mut screen, &m, 80, 24);
    m.note_painted_surface(screen.drawn_surface());
    drain(&mut wire);

    m.refresh(&mut wire).unwrap();
    screen.clear();
    m.clear_painted();
    send(&mut m, &mut wire, [Key::character('d', "")]);
    drain(&mut wire);
    receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":2,"n":1}"#);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"report-z","source":"1:10:32768"}]}"#,
    );
    receive(&mut m, &mut wire, r#"{"t":"peeked","path":"/","rows":[{"n":"w","d":true}]}"#);
    receive(&mut m, &mut wire, r#"{"t":"located","directory":"/w","path":"/w/report-z","index":0}"#);
    hold.sync(&m, clock());
    m.held = hold.hold(&m, clock(), started);
    let _ = replay_keys(&mut m, &Map::load(), &mut wire).unwrap();
    assert!(
        m.key_arm.is_empty(),
        "frame.clear() + clear_painted() while pending must refuse arm on replay"
    );
    wire::finish(wire, reader);
}
