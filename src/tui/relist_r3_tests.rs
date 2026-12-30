use super::{advance, clock, CLOCK};
use crate::jsondoc::{self, Json};
use crate::tui::{
    action_key_tests::{drain, listing},
    actions,
    input::Key,
    keymap::Map,
    model::Model,
    relist::replay_keys,
    wire::{self, count, text, Wire},
};
use std::{
    fs,
    path::PathBuf,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

fn receive(model: &mut Model, wire: &mut Wire, line: &str) {
    model.receive(jsondoc::parse(line).unwrap(), wire).unwrap();
}

fn send(model: &mut Model, wire: &mut Wire, keys: impl IntoIterator<Item = Key>) {
    let map = Map::load();
    for key in keys {
        actions::key(model, &key, &map, wire).unwrap();
    }
}

fn temp_fixture(tag: &str) -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "flea-loop4-r3-{tag}-{}-{stamp}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn loop4_r3_late_located_does_not_redirect_direct_tui_dd() {
    CLOCK.set(Some(Instant::now()));
    let (mut wire, reader) = wire::echo_wire();
    let mut m = Model::new(PathBuf::from("/w"), &Json::Null);
    (m.relist.clock, m.relist.origin) = (clock, clock());
    m.open(PathBuf::from("/w"), &mut wire).unwrap();
    receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":1,"n":60}"#);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"a.txt"}]}"#,
    );
    receive(&mut m, &mut wire, r#"{"t":"peeked","path":"/","rows":[{"n":"w","d":true}]}"#);
    drain(&mut wire);

    // Refresh a.txt (at index 0) after new entries push it to index 50.
    m.refresh(&mut wire).unwrap();
    drain(&mut wire);
    receive(&mut m, &mut wire, r#"{"t":"listed","path":"/w","listing":2,"n":60}"#);
    receive(&mut m, &mut wire, r#"{"t":"peeked","path":"/","rows":[{"n":"w","d":true}]}"#);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"b.txt"}]}"#,
    );
    drain(&mut wire);

    // Press d while locate for a.txt is still pending and b.txt sits at row 0.
    send(&mut m, &mut wire, [Key::character('d', "")]);
    drain(&mut wire);

    // Late located moves cursor to a.txt at row 50 and its window lands.
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"located","directory":"/w","path":"/w/a.txt","index":50}"#,
    );
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":2,"start":50,"rows":[{"n":"a.txt"}]}"#,
    );
    let _ = replay_keys(&mut m, &Map::load(), &mut wire).unwrap();
    drain(&mut wire);

    // Second d within 1500 ms must NEVER trash a.txt on an arm started against b.txt.
    advance(200);
    send(&mut m, &mut wire, [Key::character('d', "")]);
    let _ = replay_keys(&mut m, &Map::load(), &mut wire).unwrap();
    assert!(
        drain(&mut wire).iter().all(|line| text(line, "c") != "trash"),
        "late located must never redirect a d press from b.txt onto a.txt"
    );
    assert_eq!(m.cursor, 50);

    // Direct arm outside relist also clears when a late located moves the cursor.
    send(&mut m, &mut wire, [Key::named("Escape", "")]);
    m.cursor = 0;
    m.rows.insert(
        0,
        crate::tui::model::Row {
            name: "b.txt".into(),
            ..Default::default()
        },
    );
    m.restore_path = Some(PathBuf::from("/w/a.txt"));
    send(&mut m, &mut wire, [Key::character('d', "")]);
    drain(&mut wire);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"located","directory":"/w","path":"/w/a.txt","index":50}"#,
    );
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":2,"start":50,"rows":[{"n":"a.txt"}]}"#,
    );
    drain(&mut wire);
    advance(200);
    send(&mut m, &mut wire, [Key::character('d', "")]);
    assert!(
        drain(&mut wire).iter().all(|line| text(line, "c") != "trash"),
        "direct d arm must invalidate when located moves the cursor"
    );

    // A fresh dd pair on settled a.txt at row 50 trashes [50].
    send(&mut m, &mut wire, [Key::named("Escape", "")]);
    drain(&mut wire);
    send(
        &mut m,
        &mut wire,
        [Key::character('d', ""), Key::character('d', "")],
    );
    let trash = drain(&mut wire)
        .into_iter()
        .find(|line| text(line, "c") == "trash")
        .expect("fresh dd on settled a.txt sends trash");
    assert_eq!(trash.get("rows"), Some(&jsondoc::parse("[50]").unwrap()));
    wire::finish(wire, reader);
}

#[test]
fn loop4_r3_queued_rename_does_not_commit_against_unseen_replacement() {
    let dir = temp_fixture("rename");
    let a = dir.join("a.txt");
    let b = dir.join("b.txt");
    fs::write(&a, b"a").unwrap();
    fs::write(&b, b"b").unwrap();

    let dir_s = dir.to_string_lossy().into_owned();
    let a_s = a.to_string_lossy().into_owned();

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
        r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"a.txt"}]}"#,
    );
    drain(&mut wire);

    // Refresh on a.txt, queue F2 -> x -> Return, then land b.txt at index 0 + negative locate.
    m.refresh(&mut wire).unwrap();
    send(
        &mut m,
        &mut wire,
        [
            Key::named("F2", ""),
            Key::character('x', ""),
            Key::named("Return", ""),
        ],
    );
    drain(&mut wire);
    receive(
        &mut m,
        &mut wire,
        &format!(r#"{{"t":"listed","path":"{dir_s}","listing":2,"n":1}}"#),
    );
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"b.txt"}]}"#,
    );
    receive(
        &mut m,
        &mut wire,
        &format!(r#"{{"t":"located","directory":"{dir_s}","path":"{a_s}","index":-1}}"#),
    );
    drain(&mut wire);

    let _ = replay_keys(&mut m, &Map::load(), &mut wire).unwrap();
    assert!(
        m.editor.is_none(),
        "queued rename must refuse when a replacement file landed at the cursor"
    );
    assert!(
        drain(&mut wire).iter().all(|line| text(line, "c") != "rename"),
        "queued F2/x/Return must never rename replacement b.txt to x.txt"
    );

    // Even when a.txt is unchanged, queued Return must not commit an unseen rename before paint.
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"a.txt"}]}"#,
    );
    drain(&mut wire);
    m.refresh(&mut wire).unwrap();
    send(
        &mut m,
        &mut wire,
        [
            Key::named("F2", ""),
            Key::character('x', ""),
            Key::named("Return", ""),
        ],
    );
    drain(&mut wire);
    receive(
        &mut m,
        &mut wire,
        &format!(r#"{{"t":"listed","path":"{dir_s}","listing":3,"n":1}}"#),
    );
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":3,"start":0,"rows":[{"n":"a.txt"}]}"#,
    );
    drain(&mut wire);

    let _ = replay_keys(&mut m, &Map::load(), &mut wire).unwrap();
    assert!(
        drain(&mut wire).iter().all(|line| text(line, "c") != "rename"),
        "unseen queued Return must not commit rename before the editor paints"
    );
    let editor = m.editor.as_ref().expect("rename editor stays open for review");
    assert_eq!((editor.kind, editor.value.as_str()), ("rename", "x.txt"));

    // Fresh direct Return after paint commits rename for a.txt -> x.txt.
    send(&mut m, &mut wire, [Key::named("Return", "")]);
    let rename = drain(&mut wire)
        .into_iter()
        .find(|line| text(line, "c") == "rename")
        .expect("fresh Return commits the reviewed rename");
    assert_eq!(text(&rename, "path"), a_s);
    assert_eq!(text(&rename, "to"), "x.txt");

    wire::finish(wire, reader);
    let _ = fs::remove_file(&a);
    let _ = fs::remove_file(&b);
    let _ = fs::remove_dir(&dir);
}

#[test]
fn loop4_r3_standing_jump_prev_match_does_not_drop_following_next_match() {
    let (mut wire, reader) = wire::echo_wire();
    let mut m = listing(&mut wire, "default");
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","start":0,"rows":[{"n":"alpha-1.txt"},{"n":"b.txt"},{"n":"alpha-2.txt"}]}"#,
    );
    drain(&mut wire);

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
    let ask = drain(&mut wire)
        .into_iter()
        .rev()
        .find(|line| text(line, "c") == "fuzzyjump")
        .expect("queued jump query sent");
    assert_eq!(text(&ask, "query"), "a");
    receive(
        &mut m,
        &mut wire,
        &format!(
            r#"{{"t":"fuzzyjumped","id":{},"query":"a","n":3,"rows":[0,2],"best":0,"listing":2}}"#,
            count(&ask, "id")
        ),
    );
    drain(&mut wire);

    assert!(replay_keys(&mut m, &Map::load(), &mut wire).unwrap());
    let windows = drain(&mut wire)
        .into_iter()
        .filter(|line| text(line, "c") == "window")
        .count();
    assert_eq!(
        windows, 2,
        "both standing Jump N (wrap to last) and following n (return to first) must step"
    );
    assert_eq!(m.cursor, 0, "N wraps to 2 and trailing n returns to 0");
    assert!(m.editor.is_none());
    wire::finish(wire, reader);

    // Control: N followed by q outside Jump still opens newFolder and types "q".
    let (mut wire, reader) = wire::echo_wire();
    let mut m = listing(&mut wire, "default");
    m.refresh(&mut wire).unwrap();
    send(
        &mut m,
        &mut wire,
        [Key::character('N', "shift"), Key::character('q', "")],
    );
    receive(&mut m, &mut wire, r#"{"t":"listed","path":"/listing","listing":2,"n":2}"#);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"folder","d":true},{"n":"file"}]}"#,
    );
    assert!(replay_keys(&mut m, &Map::load(), &mut wire).unwrap());
    let editor = m.editor.as_ref().expect("N outside Jump opens mkdir");
    assert_eq!((editor.kind, editor.value.as_str()), ("mkdir", "q"));
    wire::finish(wire, reader);
}
