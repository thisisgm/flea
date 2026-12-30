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
    model.receive(crate::jsondoc::parse(line).unwrap(), wire).unwrap();
}

fn send(model: &mut Model, wire: &mut Wire, keys: impl IntoIterator<Item = Key>) {
    let map = Map::load();
    for key in keys {
        actions::key(model, &key, &map, wire).unwrap();
    }
}

fn listed(model: &mut Model, wire: &mut Wire, path: &str) {
    receive(
        model,
        wire,
        &format!(r#"{{"t":"listed","path":"{path}","listing":2,"n":4}}"#),
    );
    receive(
        model,
        wire,
        r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"other.txt"},{"n":"report-a.txt"},{"n":"report-b.txt"},{"n":"unrelated.txt"}]}"#,
    );
}

fn filtered(model: &mut Model, wire: &mut Wire, rows: &str) {
    let filter = drain(wire).into_iter().rev().find(|line| text(line, "c") == "filter")
        .expect("the live query must request matches");
    assert_eq!(text(&filter, "query"), "rep");
    receive(
        model,
        wire,
        &format!(
            r#"{{"t":"filtered","listing":{},"id":{},"query":"rep","rows":{rows}}}"#,
            wire.listing.unwrap_or(1),
            count(&filter, "id")
        ),
    );
}

#[test]
fn loop4_refresh_tui_reapplies_typing_and_accepted_filters() {
    for accepted in [false, true] {
        let (mut wire, reader) = wire::echo_wire();
        let mut model = listing(&mut wire, "default");
        receive(
            &mut model,
            &mut wire,
            r#"{"t":"rows","start":0,"rows":[{"n":"report-a.txt"},{"n":"other.txt"}]}"#,
        );
        send(&mut model, &mut wire, "/rep".chars().map(|ch| Key::character(ch, "")));
        filtered(&mut model, &mut wire, "[0]");
        if accepted {
            // Enter commits the line; the old frame still holds row actions.
            model.held = true;
            send(&mut model, &mut wire, [Key::named("Return", "")]);
            model.held = false;
        }
        model.refresh(&mut wire).unwrap();
        listed(&mut model, &mut wire, "/listing");
        assert_eq!(model.filter, "rep");
        assert_eq!(model.editor.is_none(), accepted);
        filtered(&mut model, &mut wire, "[1,2]");
        assert_eq!(model.shown(), [1, 2]);
        if accepted {
            replay_keys(&mut model, &Map::load(), &mut wire).unwrap();
            send(&mut model, &mut wire, [
                Key::character('A', "ctrl"),
                Key::character('d', ""),
                Key::character('d', ""),
            ]);
            let trash = drain(&mut wire).into_iter().find(|line| text(line, "c") == "trash")
                .expect("the accepted filter allows trash");
            assert_eq!(trash.get("rows"), Some(&crate::jsondoc::parse("[1,2]").unwrap()));
        }
        wire::finish(wire, reader);
    }
}

#[test]
fn loop4_refresh_tui_replays_keys_in_order_after_rows_land() {
    for (opener, kind) in [('/', "filter"), (';', "jump")] {
        let (mut wire, reader) = wire::echo_wire();
        let mut model = listing(&mut wire, "default");
        model.refresh(&mut wire).unwrap();
        send(&mut model, &mut wire, [
            Key::named("Down", ""),
            Key::character(opener, ""),
            Key::character('q', ""),
        ]);
        assert_eq!(model.cursor, 0);
        assert!(model.editor.is_none());
        assert!(!model.quit);
        receive(
            &mut model,
            &mut wire,
            r#"{"t":"listed","path":"/listing","listing":2,"n":2}"#,
        );
        assert!(!replay_keys(&mut model, &Map::load(), &mut wire).unwrap());
        receive(
            &mut model,
            &mut wire,
            r#"{"t":"rows","listing":2,"start":0,"rows":[{"n":"folder","d":true},{"n":"file"}]}"#,
        );
        assert!(replay_keys(&mut model, &Map::load(), &mut wire).unwrap());
        assert_eq!(model.cursor, 1);
        let editor = model.editor.as_ref().unwrap();
        assert_eq!((editor.kind, editor.value.as_str()), (kind, "q"));
        assert!(!model.quit);
        wire::finish(wire, reader);
    }
}

#[test]
fn loop4_refresh_tui_cancel_and_navigation_discard_deferred_input() {
    for cancel in ["Escape", "q", "navigate"] {
        let (mut wire, reader) = wire::echo_wire();
        let mut model = listing(&mut wire, "default");
        model.filter = "rep".into();
        model.refresh(&mut wire).unwrap();
        send(&mut model, &mut wire, [Key::named("Down", "")]);
        if cancel == "navigate" {
            listed(&mut model, &mut wire, "/listing");
            actions::navigate(&mut model, "/next".into(), &mut wire).unwrap();
            listed(&mut model, &mut wire, "/next");
        } else {
            let key = if cancel == "q" { Key::character('q', "") } else { Key::named(cancel, "") };
            send(&mut model, &mut wire, [key]);
            assert_eq!(model.quit, cancel == "q");
            listed(&mut model, &mut wire, "/listing");
        }
        assert!(!replay_keys(&mut model, &Map::load(), &mut wire).unwrap());
        if cancel != "q" {
            assert!(model.filter.is_empty());
        }
        wire::finish(wire, reader);
    }
}
