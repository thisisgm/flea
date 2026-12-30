use crate::jsondoc;
use crate::tui::{
    action_key_tests::{drain, listing},
    actions,
    input::Key,
    keymap::Map,
    model::Model,
    relist::replay_keys,
    wire::{self, count, text, Wire},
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

#[test]
fn loop4_r4_tui_erased_jump_and_escape_keep_pending_mkdir_out_of_quit() {
    // 1. Erasing Jump draft with Backspace before Return clears Jump, so N opens mkdir and q types "q".
    let (mut wire, reader) = wire::echo_wire();
    let mut m = listing(&mut wire, "default");
    m.refresh(&mut wire).unwrap();
    send(
        &mut m,
        &mut wire,
        [
            Key::character(';', ""),
            Key::character('a', ""),
            Key::named("Backspace", ""),
            Key::named("Return", ""),
            Key::character('N', "shift"),
            Key::character('q', ""),
        ],
    );
    assert!(!m.quit, "erased Jump followed by N, q must not quit");
    receive(&mut m, &mut wire, r#"{"t":"listed","path":"/listing","listing":2,"n":2}"#);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"folder","d":true},{"n":"file"}]}"#,
    );
    assert!(replay_keys(&mut m, &Map::load(), &mut wire).unwrap());
    assert!(!m.quit);
    let editor = m.editor.as_ref().expect("N after erased Jump opens mkdir");
    assert_eq!((editor.kind, editor.value.as_str()), ("mkdir", "q"));
    wire::finish(wire, reader);

    // 2. Escape cancels queued Down while keeping buffering active for subsequent pending N, q.
    let (mut wire, reader) = wire::echo_wire();
    let mut m = listing(&mut wire, "default");
    m.refresh(&mut wire).unwrap();
    send(
        &mut m,
        &mut wire,
        [
            Key::named("Down", ""),
            Key::named("Escape", ""),
            Key::character('N', "shift"),
            Key::character('q', ""),
        ],
    );
    assert!(!m.quit, "Down, Escape, N, q while pending must not quit");
    receive(&mut m, &mut wire, r#"{"t":"listed","path":"/listing","listing":2,"n":2}"#);
    receive(
        &mut m,
        &mut wire,
        r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"folder","d":true},{"n":"file"}]}"#,
    );
    assert!(replay_keys(&mut m, &Map::load(), &mut wire).unwrap());
    assert!(!m.quit);
    assert_eq!(m.cursor, 0, "cancelled Down must not replay");
    let editor = m.editor.as_ref().expect("N after Escape opens mkdir");
    assert_eq!((editor.kind, editor.value.as_str()), ("mkdir", "q"));
    wire::finish(wire, reader);

    // 3. Control: N, Escape, q still quits intentionally.
    let (mut wire, reader) = wire::echo_wire();
    let mut m = listing(&mut wire, "default");
    m.refresh(&mut wire).unwrap();
    send(
        &mut m,
        &mut wire,
        [
            Key::character('N', "shift"),
            Key::named("Escape", ""),
            Key::character('q', ""),
        ],
    );
    assert!(m.quit, "N, Escape, q must keep intentional quit working");
    wire::finish(wire, reader);
}

#[test]
fn loop4_r4_tui_interleaved_jump_step_before_fuzzyjumped_preserves_queue() {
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

    // Send another n while waiting for fuzzyjumped; waiting N, n and new n must all survive.
    send(&mut m, &mut wire, [Key::character('n', "")]);
    drain(&mut wire);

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
        windows, 3,
        "N (0->2), n (2->0), and interleaved n (0->2) must all apply after fuzzyjumped"
    );
    assert_eq!(m.cursor, 2);
    assert!(m.editor.is_none());
    wire::finish(wire, reader);
}
