use super::*;

#[test]
fn tui_contents_filter_return_replays_once_after_mark_remap() {
    filter_return_during_remap(&[("Return", "")], false, true);
}

#[test]
fn tui_contents_filter_return_waits_for_the_matching_row_window() {
    filter_return_during_remap(&[("Return", "")], true, true);
}

#[test]
fn tui_contents_filter_return_obeys_cancellation_during_mark_remap() {
    for keys in [
        &[("Return", ""), ("Escape", "")][..],
        &[("Return", ""), ("Down", "")],
        &[("Down", "")],
        &[("Return", "shift")],
    ] {
        filter_return_during_remap(keys, false, false);
    }
}

fn filter_return_during_remap(keys: &[(&str, &str)], unloaded: bool, chooses: bool) {
    let (mut w, reader) = wire::echo_wire();
    let mut m = listing(&mut w, "default");
    m.choosing = true;
    let r#gen = enter(&mut m, &mut w, "needle");
    land(&mut m, &mut w, r#gen, 51, &["ax.log", "b.log"]);
    press(&mut m, &mut w, Key::character('v', ""));
    press(&mut m, &mut w, Key::character('/', ""));
    press(&mut m, &mut w, Key::character('x', ""));
    let sent = drain(&mut w);
    let old = sent.iter().find(|v| text(v, "c") == "filter").unwrap();
    answer_filter(&mut m, &mut w, old, 51, &[0]);

    let (start, hits): (_, &[_]) = if unloaded {
        (0, &["b.log"])
    } else {
        (1, &["ax.log"])
    };
    metadata(&mut m, &mut w, r#gen, 52, start, hits);
    refreshing(&mut m, &mut w, r#gen, 52, 2);
    rows(&mut m, &mut w, r#gen, 52, start, hits);
    for (key, mods) in keys {
        press(&mut m, &mut w, Key::named(key, mods));
    }
    assert!(drain(&mut w).iter().all(|line| text(line, "c") != "paths"));
    remap_marks(&mut m, &mut w, r#gen, 52, &[(1, "ax.log")], Some(1), false);
    let sent = drain(&mut w);
    if let Some(current) = sent.iter().find(|v| text(v, "c") == "filter") {
        answer_filter(&mut m, &mut w, current, 51, &[0]);
        assert!(drain(&mut w).iter().all(|line| text(line, "c") != "paths"));
        answer_filter(&mut m, &mut w, current, 52, &[1]);
        if unloaded {
            let sent = drain(&mut w);
            assert!(sent.iter().all(|line| text(line, "c") != "paths"));
            assert!(
                sent.iter().any(|line| text(line, "c") == "window" && count(line, "start") == 1)
            );
            metadata(&mut m, &mut w, r#gen, 52, 1, &["ax.log"]);
            rows(&mut m, &mut w, r#gen, 52, 1, &["ax.log"]);
        }
        answer_filter(&mut m, &mut w, current, 52, &[1]);
    }
    let sent = drain(&mut w);
    let paths: Vec<_> = sent.iter().filter(|line| text(line, "c") == "paths").collect();
    assert_eq!(paths.len(), usize::from(chooses), "one Return chooses once");
    if chooses {
        assert_eq!(count(paths[0], "listing"), 52);
        assert_eq!(
            paths[0].get("rows"),
            Some(&crate::jsondoc::parse("[1]").unwrap())
        );
        assert_eq!(m.rows[&1].name, "ax.log");
    }
    wire::finish(w, reader);
}
