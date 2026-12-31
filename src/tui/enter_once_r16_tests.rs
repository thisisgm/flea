use super::*;

fn setup_missing_row_filter_relist(w: &mut Wire) -> Model {
    let mut m = listing(w, "default");
    m.resize_body(2);
    m.open(m.path.clone(), w).unwrap();
    drain(w);
    press(&mut m, w, Key::character('/', ""));
    for c in "needle".chars() {
        press(&mut m, w, Key::character(c, ""));
    }
    press(&mut m, w, Key::named("Return", ""));
    receive(&mut m, w, r#"{"t":"listed","n":3,"listing":2}"#);
    receive(
        &mut m,
        w,
        r#"{"t":"located","directory":"/listing","path":"/listing/folder","index":0}"#,
    );
    receive(
        &mut m,
        w,
        r#"{"t":"rows","start":0,"rows":[{"n":"folder","d":true},{"n":"leaf","d":true}],"listing":2}"#,
    );
    drain(w);

    assert!(crate::tui::relist::replay_keys(&mut m, &Map::load(), w).unwrap());
    let id = filter_request_id(&drain(w));
    assert!(
        m.editor.is_none()
            && m.name_filter.waiting
            && m.name_filter.enter_after
            && m.pending.is_none()
    );

    receive(
        &mut m,
        w,
        &format!(r#"{{"t":"filtered","id":{id},"query":"needle","n":3,"rows":[2],"listing":2}}"#),
    );
    let sent = drain(w);
    assert!(
        sent.iter()
            .any(|v| text(v, "c") == "window" && count(v, "start") == 2 && count(v, "count") == 1),
        "missing matching row outside held window must request window(2, 1)"
    );
    assert!(
        sent.iter().all(|v| text(v, "c") != "list"),
        "missing row must not send list before rows arrive"
    );
    assert!(m.pending.is_none() && !m.rows.contains_key(&2) && m.cursor == 2);
    m
}

// A lone queued Return on an ordinary folder keeps enter_after across the missing-row window fetch and opens once rows land.
#[test]
fn loop4_r16_tui_queued_return_opens_ordinary_folder_after_missing_row_window() {
    let (mut w, reader) = wire::echo_wire();
    let mut m = setup_missing_row_filter_relist(&mut w);
    assert!(
        m.name_filter.enter_after,
        "ordinary listing must retain enter_after while the matching row window is in flight"
    );

    receive(
        &mut m,
        &mut w,
        r#"{"t":"rows","start":2,"rows":[{"n":"needle","d":true}],"listing":2}"#,
    );
    let sent = drain(&mut w);
    let lists: Vec<_> = sent.iter().filter(|v| text(v, "c") == "list").collect();
    assert_eq!(
        lists.len(),
        1,
        "delivering the matching row must send exactly one list request"
    );
    assert_eq!(text(lists[0], "path"), "/listing/needle");
    assert_eq!(m.pending.as_deref(), Some(Path::new("/listing/needle")));
    assert!(!m.name_filter.enter_after);
    wire::finish(w, reader);
}

// Down arriving before the missing-row window lands cancels enter_after so delivering rows sends zero list requests.
#[test]
fn loop4_r16_tui_down_before_missing_row_window_cancels_queued_filter_return() {
    let (mut w, reader) = wire::echo_wire();
    let mut m = setup_missing_row_filter_relist(&mut w);
    assert!(
        m.name_filter.enter_after,
        "enter_after must remain armed until Down cancels it"
    );

    press(&mut m, &mut w, Key::named("Down", ""));
    assert!(
        !m.name_filter.enter_after,
        "Down before rows must cancel enter_after"
    );

    receive(
        &mut m,
        &mut w,
        r#"{"t":"rows","start":2,"rows":[{"n":"needle","d":true}],"listing":2}"#,
    );
    assert!(drain(&mut w).iter().all(|v| text(v, "c") != "list"));
    assert!(m.pending.is_none());
    assert!(crate::tui::relist::replay_keys(&mut m, &Map::load(), &mut w).unwrap());
    assert!(drain(&mut w).iter().all(|v| text(v, "c") != "list"));
    assert!(m.pending.is_none() && m.cursor == 2);
    wire::finish(w, reader);
}

// Empty filter answers, listing invalidation, and loss of input ownership clear a waiting missing-row Return cleanly.
#[test]
fn loop4_r16_tui_missing_row_filter_return_cancels_on_empty_invalidation_and_focus_loss() {
    // Empty filter answer clears enter_after immediately.
    let (mut w, reader) = wire::echo_wire();
    let mut m = listing(&mut w, "default");
    m.resize_body(2);
    let id = typed_filter(&mut m, &mut w);
    press(&mut m, &mut w, Key::named("Return", ""));
    assert!(m.name_filter.enter_after);
    receive(
        &mut m,
        &mut w,
        &format!(r#"{{"t":"filtered","id":{id},"query":"fold","n":2,"rows":[],"listing":1}}"#),
    );
    assert!(!m.name_filter.enter_after && m.pending.is_none());
    assert!(drain(&mut w).iter().all(|v| text(v, "c") != "list"));
    wire::finish(w, reader);

    // Listing invalidation before the missing row arrives clears enter_after.
    let (mut w, reader) = wire::echo_wire();
    let mut m = setup_missing_row_filter_relist(&mut w);
    assert!(m.name_filter.enter_after);
    receive(&mut m, &mut w, r#"{"t":"listed","n":3,"listing":3}"#);
    assert!(!m.name_filter.enter_after && m.pending.is_none());
    drain(&mut w);
    receive(
        &mut m,
        &mut w,
        r#"{"t":"rows","start":2,"rows":[{"n":"needle","d":true}],"listing":3}"#,
    );
    assert!(drain(&mut w).iter().all(|v| text(v, "c") != "list"));
    assert!(m.pending.is_none());
    wire::finish(w, reader);

    // Loss of input ownership before the missing row arrives cancels enter_after.
    let (mut w, reader) = wire::echo_wire();
    let mut m = setup_missing_row_filter_relist(&mut w);
    assert!(m.name_filter.enter_after);
    m.menu = true;
    receive(
        &mut m,
        &mut w,
        r#"{"t":"rows","start":2,"rows":[{"n":"needle","d":true}],"listing":2}"#,
    );
    assert!(!m.name_filter.enter_after && m.pending.is_none());
    assert!(drain(&mut w).iter().all(|v| text(v, "c") != "list"));
    wire::finish(w, reader);
}
