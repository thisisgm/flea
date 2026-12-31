use super::{enter, listed, metadata, press, receive};
use crate::jsondoc::{self, Json};
use crate::tui::{
    action_key_tests::{drain, listing},
    input::Key,
    model::Model,
    wire::{self, text},
};
use std::{
    cell::Cell,
    time::{Duration, Instant},
};

thread_local!(static CLOCK: Cell<Option<Instant>> = const { Cell::new(None) });

fn clock() -> Instant {
    CLOCK.get().unwrap()
}

fn advance(ms: u64) {
    CLOCK.set(Some(clock() + Duration::from_millis(ms)));
}

fn rows_with_source(
    m: &mut Model,
    w: &mut wire::Wire,
    r#gen: usize,
    listing_id: usize,
    start: usize,
    name: &str,
    source: &str,
) {
    let row = Json::Obj(vec![
        ("n".into(), wire::word(name)),
        ("d".into(), Json::Bool(false)),
        ("s".into(), wire::number(42)),
        ("p".into(), wire::number(33188)),
        ("m".into(), wire::number(1700000000)),
        ("source".into(), wire::word(source)),
    ]);
    m.receive(
        Json::Obj(vec![
            ("t".into(), wire::word("rows")),
            ("gen".into(), wire::number(r#gen)),
            ("listing".into(), wire::number(listing_id)),
            ("start".into(), wire::number(start)),
            ("rows".into(), Json::Arr(vec![row])),
        ]),
        w,
    )
    .unwrap();
}

#[test]
fn loop4_r5_tui_contents_window_source_change_disarms_dd_for_cursor_and_marks() {
    CLOCK.set(Some(Instant::now()));
    let (mut w, reader) = wire::echo_wire();
    let mut m = listing(&mut w, "default");
    m.relist.clock = clock;

    let r#gen = enter(&mut m, &mut w, "needle");
    metadata(&mut m, &mut w, r#gen, 51, 0, &["notes.txt"]);
    listed(&mut m, &mut w, r#gen, 51, 1);
    rows_with_source(&mut m, &mut w, r#gen, 51, 0, "notes.txt", "1:10:32768");
    receive(
        &mut m,
        &mut w,
        &format!(r#"{{"t":"searched","gen":{gen},"n":1,"scanned":8,"ms":1.0,"walking":false}}"#),
    );
    drain(&mut w);

    // 1. Cursor hit: same-listing resize window with a different source must not trash.
    press(&mut m, &mut w, Key::character('d', ""));
    assert_eq!(m.key_arm, "trashArm");
    m.resize_body(24);
    m.window(&mut w).unwrap();
    drain(&mut w);
    metadata(&mut m, &mut w, r#gen, 51, 0, &["notes.txt"]);
    rows_with_source(&mut m, &mut w, r#gen, 51, 0, "notes.txt", "1:11:32768");
    advance(200);
    press(&mut m, &mut w, Key::character('d', ""));
    assert!(
        drain(&mut w).iter().all(|v| text(v, "c") != "trash"),
        "tagged contents window with a changed source must not trash cursor hit"
    );

    // 2. Marked hit: same-listing resize window with a different source must not trash.
    advance(1600);
    m.selected.insert(0);
    m.remember_selection();
    drain(&mut w);
    press(&mut m, &mut w, Key::character('d', ""));
    assert_eq!(m.key_arm, "trashArm");
    metadata(&mut m, &mut w, r#gen, 51, 0, &["notes.txt"]);
    rows_with_source(&mut m, &mut w, r#gen, 51, 0, "notes.txt", "1:12:32768");
    advance(200);
    press(&mut m, &mut w, Key::character('d', ""));
    assert!(
        drain(&mut w).iter().all(|v| text(v, "c") != "trash"),
        "tagged contents window with a changed source must not trash marked hit"
    );

    // 3. Positive controls: unchanged source in a tagged resize window confirms dd for marks and cursor.
    advance(1600);
    press(&mut m, &mut w, Key::character('d', ""));
    assert_eq!(m.key_arm, "trashArm");
    metadata(&mut m, &mut w, r#gen, 51, 0, &["notes.txt"]);
    rows_with_source(&mut m, &mut w, r#gen, 51, 0, "notes.txt", "1:12:32768");
    advance(200);
    press(&mut m, &mut w, Key::character('d', ""));
    let marked_trash = drain(&mut w)
        .into_iter()
        .find(|v| text(v, "c") == "trash")
        .expect("unchanged source in tagged contents window confirms marked dd");
    assert_eq!(marked_trash.get("rows"), Some(&jsondoc::parse("[0]").unwrap()));

    advance(1600);
    m.selected.clear();
    m.remember_selection();
    drain(&mut w);
    press(&mut m, &mut w, Key::character('d', ""));
    assert_eq!(m.key_arm, "trashArm");
    metadata(&mut m, &mut w, r#gen, 51, 0, &["notes.txt"]);
    rows_with_source(&mut m, &mut w, r#gen, 51, 0, "notes.txt", "1:12:32768");
    advance(200);
    press(&mut m, &mut w, Key::character('d', ""));
    let cursor_trash = drain(&mut w)
        .into_iter()
        .find(|v| text(v, "c") == "trash")
        .expect("unchanged source in tagged contents window confirms cursor dd");
    assert_eq!(cursor_trash.get("rows"), Some(&jsondoc::parse("[0]").unwrap()));
    wire::finish(w, reader);
}
