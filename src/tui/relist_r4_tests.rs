use super::{advance, clock, fixture::OwnedFixture, CLOCK};
use crate::jsondoc::{self, Json};
use crate::tui::{
    action_key_tests::{drain, listing},
    actions,
    hold::Hold,
    input::Key,
    keymap::Map,
    model::Model,
    relist::replay_keys,
    wire::{self, text, Wire},
};
use std::{path::PathBuf, time::Instant};

fn receive(model: &mut Model, wire: &mut Wire, line: &str) {
    model.receive(jsondoc::parse(line).unwrap(), wire).unwrap();
}

fn send(model: &mut Model, wire: &mut Wire, keys: impl IntoIterator<Item = Key>) {
    let map = Map::load();
    for key in keys {
        actions::key(model, &key, &map, wire).unwrap();
    }
}

#[test]
fn loop4_r4_tui_same_listing_window_source_change_and_unprovable_marks_do_not_trash() {
    CLOCK.set(Some(Instant::now()));

    // 1. Equal-metadata cursor replacement with a new source in a same-listing window must not trash.
    let (mut wire, reader) = wire::echo_wire();
    let mut m = Model::new(PathBuf::from("/w"), &Json::Null);
    (m.relist.clock, m.relist.origin) = (clock, clock());
    m.open(PathBuf::from("/w"), &mut wire).unwrap();
    receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":1,"n":1}"#);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"a.txt","d":false,"s":42,"p":33188,"m":1700000000,"source":"1:10:32768"}]}"#,
    );
    drain(&mut wire);

    send(&mut m, &mut wire, [Key::character('d', "")]);
    assert_eq!(m.key_arm, "trashArm");
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"a.txt","d":false,"s":42,"p":33188,"m":1700000000,"source":"1:11:32768"}]}"#,
    );
    advance(200);
    send(&mut m, &mut wire, [Key::character('d', "")]);
    assert!(
        drain(&mut wire).iter().all(|line| text(line, "c") != "trash"),
        "same-listing window with a different source must not trash replacement"
    );

    // Control: same-listing window keeping identical source confirms dd, and fresh settled dd works.
    send(&mut m, &mut wire, [Key::named("Escape", "")]);
    drain(&mut wire);
    send(&mut m, &mut wire, [Key::character('d', "")]);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"a.txt","d":false,"s":42,"p":33188,"m":1700000000,"source":"1:11:32768"}]}"#,
    );
    advance(200);
    send(&mut m, &mut wire, [Key::character('d', "")]);
    let trash = drain(&mut wire)
        .into_iter()
        .find(|line| text(line, "c") == "trash")
        .expect("same-source window refresh confirms dd");
    assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[0]").unwrap()));
    wire::finish(wire, reader);

    // 2. Marks exceeding loaded rows: fresh settled dd works, window change with changed mark refuses.
    let (mut wire, reader) = wire::echo_wire();
    let mut m = Model::new(PathBuf::from("/w"), &Json::Null);
    (m.relist.clock, m.relist.origin) = (clock, clock());
    m.open(PathBuf::from("/w"), &mut wire).unwrap();
    receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":1,"n":10}"#);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"a.txt","s":10,"p":33188,"m":1700000000,"source":"1:10:32768"},{"n":"b.txt","s":10,"p":33188,"m":1700000000,"source":"1:11:32768"}]}"#,
    );
    m.selected.extend([0, 1, 2]);
    drain(&mut wire);

    send(&mut m, &mut wire, [Key::character('d', ""), Key::character('d', "")]);
    let fresh = drain(&mut wire)
        .into_iter()
        .find(|line| text(line, "c") == "trash")
        .expect("fresh settled dd with >loaded marks still works");
    assert_eq!(fresh.get("rows"), Some(&jsondoc::parse("[0,1,2]").unwrap()));

    send(&mut m, &mut wire, [Key::character('d', "")]);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"a.txt","s":10,"p":33188,"m":1700000000,"source":"1:10:32768"},{"n":"b.txt","s":10,"p":33188,"m":1700000000,"source":"1:99:32768"}]}"#,
    );
    advance(200);
    send(&mut m, &mut wire, [Key::character('d', "")]);
    assert!(
        drain(&mut wire).iter().all(|line| text(line, "c") != "trash"),
        "window change with unprovable >loaded marks must require a new arm"
    );

    // 3. Loaded marks with one changed source in a same-listing window must refuse.
    send(&mut m, &mut wire, [Key::named("Escape", "")]);
    m.selected.clear();
    m.selected.extend([0, 1]);
    drain(&mut wire);
    send(&mut m, &mut wire, [Key::character('d', "")]);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"a.txt","s":10,"p":33188,"m":1700000000,"source":"1:10:32768"},{"n":"b.txt","s":10,"p":33188,"m":1700000000,"source":"1:100:32768"}]}"#,
    );
    advance(200);
    send(&mut m, &mut wire, [Key::character('d', "")]);
    assert!(
        drain(&mut wire).iter().all(|line| text(line, "c") != "trash"),
        "changed source on a loaded marked row must not trash"
    );
    wire::finish(wire, reader);

    // 4. Queued F2 Rename on an equal-metadata different-source replacement must never open.
    let fixture = OwnedFixture::new("f2-source");
    let dir = fixture.root().to_path_buf();
    let _a = fixture.write_file("a.txt", b"a");
    let dir_s = dir.to_string_lossy().into_owned();

    let (mut wire, reader) = wire::echo_wire();
    let mut m = Model::new(dir.clone(), &Json::Null);
    m.open(dir.clone(), &mut wire).unwrap();
    receive(
        &mut m,
        &mut wire,
        &format!(r#"{{"t":"listed","path":"{dir_s}","listing":1,"n":1}}"#),
    );
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"a.txt","d":false,"s":1,"p":33188,"m":1700000000,"source":"1:10:32768"}]}"#,
    );
    drain(&mut wire);

    m.refresh(&mut wire).unwrap();
    send(&mut m, &mut wire, [Key::named("F2", ""), Key::character('x', "")]);
    drain(&mut wire);
    receive(
        &mut m,
        &mut wire,
        &format!(r#"{{"t":"listed","path":"{dir_s}","listing":2,"n":1}}"#),
    );
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"a.txt","d":false,"s":1,"p":33188,"m":1700000000,"source":"1:11:32768"}]}"#,
    );
    drain(&mut wire);

    let _ = replay_keys(&mut m, &Map::load(), &mut wire).unwrap();
    assert!(
        m.editor.is_none(),
        "queued F2 must refuse equal-metadata replacement with a different source"
    );
    wire::finish(wire, reader);
}

#[test]
fn loop4_r4_tui_held_frame_never_arms_unseen_replacement_for_dd_or_rename() {
    CLOCK.set(Some(Instant::now()));

    // 1. Held frame with unseen replacement B at row 0: single d while held must never arm B.
    let (mut wire, reader) = wire::echo_wire();
    let mut m = Model::new(PathBuf::from("/w"), &Json::Null);
    (m.relist.clock, m.relist.origin) = (clock, clock());
    let mut hold = Hold::new();
    let started = clock();
    m.open(PathBuf::from("/w"), &mut wire).unwrap();
    receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":1,"n":1}"#);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"a.txt","source":"1:10:32768"}]}"#,
    );
    receive(&mut m, &mut wire, r#"{"t":"peeked","path":"/","rows":[{"n":"w","d":true}]}"#);
    hold.sync(&m, clock());
    hold.mark_painted();
    m.held = hold.hold(&m, clock(), started);
    assert!(!m.held);
    drain(&mut wire);

    m.refresh(&mut wire).unwrap();
    hold.sync(&m, clock());
    receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":2,"n":1}"#);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"b.txt","source":"1:20:32768"}]}"#,
    );
    hold.sync(&m, clock());
    m.held = hold.hold(&m, clock(), started);
    assert!(m.held, "frame must stay held while peeked is delayed within hold cap");
    drain(&mut wire);

    send(&mut m, &mut wire, [Key::character('d', "")]);
    drain(&mut wire);

    receive(&mut m, &mut wire, r#"{"t":"peeked","path":"/","rows":[{"n":"w","d":true}]}"#);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"located","directory":"/w","path":"/w/a.txt","index":-1}"#,
    );
    hold.sync(&m, clock());
    m.held = hold.hold(&m, clock(), started);
    assert!(!m.held);
    let _ = replay_keys(&mut m, &Map::load(), &mut wire).unwrap();
    assert!(
        m.key_arm.is_empty(),
        "held d pressed while A was painted must not arm unseen replacement B"
    );
    drain(&mut wire);

    advance(200);
    send(&mut m, &mut wire, [Key::character('d', "")]);
    assert!(
        drain(&mut wire).iter().all(|line| text(line, "c") != "trash"),
        "direct second d after held first d must not trash replacement B"
    );
    wire::finish(wire, reader);

    // 2. Same held frame with F2: replacement rename editor must never open.
    let fixture = OwnedFixture::new("held-f2");
    let dir = fixture.root().to_path_buf();
    let a = fixture.write_file("a.txt", b"a");
    let _b = fixture.write_file("b.txt", b"b");
    let dir_s = dir.to_string_lossy().into_owned();
    let a_s = a.to_string_lossy().into_owned();
    let parent_s = dir.parent().unwrap().to_string_lossy().into_owned();

    let (mut wire, reader) = wire::echo_wire();
    let mut m = Model::new(dir.clone(), &Json::Null);
    (m.relist.clock, m.relist.origin) = (clock, clock());
    let mut hold = Hold::new();
    let started = clock();
    m.open(dir.clone(), &mut wire).unwrap();
    receive(
        &mut m,
        &mut wire,
        &format!(r#"{{"t":"listed","path":"{dir_s}","listing":1,"n":1}}"#),
    );
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"a.txt","source":"1:10:32768"}]}"#,
    );
    receive(
        &mut m,
        &mut wire,
        &format!(r#"{{"t":"peeked","path":"{parent_s}","rows":[]}}"#),
    );
    hold.sync(&m, clock());
    hold.mark_painted();
    m.held = hold.hold(&m, clock(), started);
    drain(&mut wire);

    m.refresh(&mut wire).unwrap();
    hold.sync(&m, clock());
    receive(
        &mut m,
        &mut wire,
        &format!(r#"{{"t":"listed","path":"{dir_s}","listing":2,"n":1}}"#),
    );
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"b.txt","source":"1:20:32768"}]}"#,
    );
    hold.sync(&m, clock());
    m.held = hold.hold(&m, clock(), started);
    assert!(m.held);

    send(&mut m, &mut wire, [Key::named("F2", "")]);
    receive(
        &mut m,
        &mut wire,
        &format!(r#"{{"t":"peeked","path":"{parent_s}","rows":[]}}"#),
    );
    receive(
        &mut m,
        &mut wire,
        &format!(r#"{{"t":"located","directory":"{dir_s}","path":"{a_s}","index":-1}}"#),
    );
    hold.sync(&m, clock());
    m.held = hold.hold(&m, clock(), started);
    assert!(!m.held);
    let _ = replay_keys(&mut m, &Map::load(), &mut wire).unwrap();
    assert!(
        m.editor.is_none(),
        "held F2 pressed while A was painted must never open rename on unseen B"
    );
    wire::finish(wire, reader);

    // 3. Control: movement and query keys buffered while held still replay cleanly.
    let (mut wire, reader) = wire::echo_wire();
    let mut m = listing(&mut wire, "default");
    m.refresh(&mut wire).unwrap();
    receive(&mut m, &mut wire, r#"{"t":"listed","path":"/listing","listing":2,"n":2}"#);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"folder","d":true},{"n":"b.txt"}]}"#,
    );
    m.held = true;
    send(
        &mut m,
        &mut wire,
        [Key::named("Down", ""), Key::character('/', ""), Key::character('b', "")],
    );
    m.held = false;
    assert!(replay_keys(&mut m, &Map::load(), &mut wire).unwrap());
    assert_eq!(m.cursor, 1);
    let editor = m.editor.as_ref().expect("filter opens after held replay");
    assert_eq!((editor.kind, editor.value.as_str()), ("filter", "b"));
    wire::finish(wire, reader);
}
