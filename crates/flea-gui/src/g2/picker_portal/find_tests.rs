// "/" in the chooser on the production Picker: real keys, the listing child's lines, the filter answer and its strip (#312, #319).
use super::*;
use gpui::{KeyDownEvent, Keystroke, Modifiers};

fn listed(f: &mut Fixture, names: &[&str]) {
    let rows: Vec<String> = names
        .iter()
        .map(|name| {
            format!(r#"{{"n":"{name}","d":false,"s":3,"m":0,"p":33188,"i":"text-x-generic"}}"#)
        })
        .collect();
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"listed","n":{},"read":0.000,"sort":0.000,"v":1,"w":true,"path":"/d"}}"#,
        names.len()
    )));
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"rows","start":0,"rows":[{}],"listing":1}}"#,
        rows.join(",")
    )));
    f.cx.run_until_parked();
}

fn press(f: &mut Fixture, key: &str, text: Option<&str>) {
    if let Some(text) = text
        && text != "/"
        && f.read(|picker| picker.find.owner.typing())
    {
        f.cx.simulate_input(text);
        f.cx.run_until_parked();
        return;
    }
    let keystroke = Keystroke {
        key: key.into(),
        key_char: text.map(Into::into),
        modifiers: Modifiers::default(),
        ..Default::default()
    };
    let event = KeyDownEvent {
        keystroke,
        is_held: false,
        prefer_character_input: false,
    };
    let picker = f.picker.clone();
    f.cx.update(|window, cx| picker.update(cx, |picker, cx| picker.key(&event, window, cx)));
    f.cx.run_until_parked();
}

fn answer(f: &mut Fixture, id: u64, query: &str, rows: &str) {
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"filtered","id":{id},"query":"{query}","n":4,"rows":[{rows}],"ms":0.010,"listing":1}}"#
    )));
    f.cx.run_until_parked();
}

fn strip(f: &mut Fixture) -> Option<(String, bool, String)> {
    f.read(|picker| {
        picker.find.owner.up().then(|| {
            let shown = picker.listing.shown_total;
            (
                picker.find.owner.query().to_owned(),
                picker.find.owner.typing(),
                shown.to_string(),
            )
        })
    })
}

#[gpui::test]
fn filter_reserves_one_header_height_and_keeps_its_rule_above_the_rows(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    listed(&mut f, &["alpha.txt", "notes.txt"]);
    press(&mut f, "/", Some("/"));
    for (base, height) in [(14, 30.), (20, 43.)] {
        f.cx.update(|window, cx| {
            cx.set_global(crate::presentation::Fonts::from_sources(
                "",
                "",
                "monospace".into(),
            ));
            cx.set_global(crate::list::Typeface::omarchy_default().at_base(base));
            window.refresh();
            window.draw(cx).clear(cx);
        });
        let header = f.cx.debug_bounds("pk2-header").unwrap();
        let rows = f.cx.debug_bounds("pk2-listing").unwrap();
        let input = f.read(|picker| picker.find.drawn.borrow().bounds.unwrap());
        assert_eq!(header.size.height, gpui::px(height));
        assert_eq!(input.top(), header.bottom());
        assert_eq!(input.bottom() + gpui::px(1.), rows.top());
        assert_eq!(rows.top() - header.bottom(), gpui::px(height));
    }
}

#[gpui::test]
fn short_queries_show_every_glyph_inside_one_focused_strip(cx: &mut TestAppContext) {
    use gpui::px;

    for (query, request) in [("a", 1), ("dxf", 3)] {
        let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
        listed(
            &mut f,
            &["alpha.txt", "drawing.dxf", "notes.txt", "zeta.md"],
        );
        press(&mut f, "/", Some("/"));
        press(&mut f, query, Some(query));
        answer(&mut f, request, query, "0,1");
        assert_eq!(strip(&mut f), Some((query.into(), true, "2".into())));
        let picker = f.picker.clone();
        f.cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            let drawn = picker.read(cx).find.drawn.borrow();
            let slot = drawn.bounds.unwrap();
            let scale = window.scale_factor();
            let quads = window.painted_quads();
            assert!(quads.iter().any(|q| {
                q.bounds.top().0 == f32::from(slot.top()) * scale
                    && q.bounds.size.width.0 > f32::from(slot.size.width) * scale
                    && q.border_widths.top.0 > 0.
            }));
            let duplicated = quads.iter().any(|q| {
                q.bounds.left().0 == f32::from(slot.left()) * scale
                    && q.bounds.top().0 == f32::from(slot.top()) * scale
                    && (q.border_widths.top.0 > 0.
                        || q.bounds.size.height.0 == f32::from(slot.size.height) * scale)
            });
            assert!(!duplicated, "{query}: duplicate query border or focus bar");
            assert_eq!(drawn.line.scroll, px(0.), "{query}");
            assert!(drawn.line.run.as_ref().unwrap().line().width <= slot.size.width);
        });
    }
}

#[gpui::test]
fn slash_filters_the_whole_listing_and_enter_opens_the_single_match(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    listed(&mut f, &["alpha.txt", "notes.txt", "nuts.txt", "zeta.md"]);
    let before = f.listing.sent().len();
    press(&mut f, "/", Some("/"));
    assert_eq!(
        strip(&mut f),
        Some((String::new(), true, "4".into())),
        "/ opens the filter line with its caret"
    );
    assert_eq!(
        f.listing.sent().len(),
        before,
        "nothing is asked until a key is typed"
    );
    press(&mut f, "n", Some("n"));
    assert_eq!(
        f.listing.sent().last().map(String::as_str),
        Some(r#"{"c":"filter","query":"n","id":1}"#),
        "the typed key asks the listing child for the whole folder"
    );
    answer(&mut f, 1, "n", "1,2");
    assert_eq!(strip(&mut f), Some(("n".into(), true, "2".into())));
    assert_eq!(
        f.read(|picker| picker.listing.cursor),
        1,
        "the cursor takes the first match"
    );
    assert_eq!(
        f.read(|picker| picker.hints().to_string()),
        "enter open \u{b7} esc clears"
    );
    let drawn = f.read(|picker| picker.browse.listing.clone());
    assert_eq!(
        f.cx.update(|_, cx| drawn.read(cx).shown().map(<[usize]>::to_vec)),
        Some(vec![1, 2]),
        "the list draws only the matches"
    );
    press(&mut f, "o", Some("o"));
    press(&mut f, "enter", None);
    assert!(
        f.checks.sent().is_empty(),
        "Enter waits for the newest answer"
    );
    answer(&mut f, 2, "no", "1");
    assert_eq!(
        f.checks.sent(),
        [
            r#"{"op":"mark","path":"/d/notes.txt","directory":false,"multiple":false,"c":"picker","id":1}"#
        ],
        "Enter on the line opens the one exact match"
    );
}

#[gpui::test]
fn escape_clears_the_filter_first_and_a_second_escape_cancels(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    listed(&mut f, &["alpha.txt", "notes.txt", "nuts.txt", "zeta.md"]);
    press(&mut f, "/", Some("/"));
    press(&mut f, "n", Some("n"));
    answer(&mut f, 1, "n", "1,2");
    press(&mut f, "home", None);
    assert_eq!(
        strip(&mut f),
        Some(("n".into(), false, "2".into())),
        "Enter commits the line, the filter stands"
    );
    press(&mut f, "down", None);
    assert_eq!(
        f.read(|picker| picker.listing.cursor),
        2,
        "a step goes to the next match, not the next row"
    );
    press(&mut f, "escape", None);
    assert_eq!(strip(&mut f), None, "the first esc clears the filter");
    assert_eq!(f.read(|picker| picker.listing.shown_total), 4);
    assert!(f.written().is_none(), "and does not cancel");
    press(&mut f, "escape", None);
    f.settle(|f| f.written().is_some());
    assert_eq!(f.written().as_deref(), Some(r#"{"response":1}"#));
}

fn chord(f: &mut Fixture, key: &str) {
    let keystroke = Keystroke {
        key: key.into(),
        modifiers: Modifiers {
            control: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let event = KeyDownEvent {
        keystroke,
        is_held: false,
        prefer_character_input: false,
    };
    let picker = f.picker.clone();
    f.cx.update(|window, cx| picker.update(cx, |picker, cx| picker.key(&event, window, cx)));
    f.cx.run_until_parked();
}

#[gpui::test]
fn a_key_the_line_declines_returns_once_and_leaves_the_caret(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    // The matches sit apart and off row 0, so neither a step nor a leaked key looks like the list's own move.
    listed(&mut f, &["alpha.txt", "notes.txt", "zeta.md", "nuts.txt"]);
    press(&mut f, "/", Some("/"));
    press(&mut f, "n", Some("n"));
    answer(&mut f, 1, "n", "1,3");
    press(&mut f, "tab", None);
    press(&mut f, "f5", None);
    chord(&mut f, "k");
    assert_eq!(
        strip(&mut f),
        Some(("n".into(), true, "2".into())),
        "Tab, an F-key and an unbound chord are consumed on the line and keep its caret"
    );
    assert_eq!(f.read(|picker| picker.listing.cursor), 1);
    press(&mut f, "down", None);
    assert_eq!(
        strip(&mut f),
        Some(("n".into(), false, "2".into())),
        "a key that leaves the line commits it first"
    );
    assert_eq!(
        f.read(|picker| picker.listing.cursor),
        3,
        "and the same key's second pass steps to the next match"
    );
}

#[gpui::test]
fn a_cursor_key_on_an_empty_line_closes_it_and_returns(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    listed(&mut f, &["alpha.txt", "notes.txt"]);
    press(&mut f, "/", Some("/"));
    assert_eq!(strip(&mut f), Some((String::new(), true, "2".into())));
    press(&mut f, "down", None);
    assert_eq!(
        strip(&mut f),
        None,
        "an empty line has nothing to stand, so it closes"
    );
    assert_eq!(
        f.read(|picker| picker.listing.cursor),
        1,
        "and the key still moves the list, which owns it once nothing is drawn"
    );
}

#[gpui::test]
fn the_shown_count_is_the_backend_total_after_the_type_chip(cx: &mut TestAppContext) {
    let mut f = fixture(
        cx,
        r#"{"folder":"/d","filters":[{"label":"Text","globs":["*.txt"]}]}"#,
        None,
    );
    f.cx.run_until_parked();
    assert!(
        f.listing
            .sent()
            .iter()
            .any(|line| line.contains(r#""pickerGlobs":["*.txt"]"#)),
        "the chip narrows on the backend: {:?}",
        f.listing.sent()
    );
    listed(&mut f, &["a.txt", "b.txt"]);
    assert_eq!(f.read(|picker| picker.listing.shown_total), 2);
    press(&mut f, "/", Some("/"));
    press(&mut f, "a", Some("a"));
    answer(&mut f, 1, "a", "0");
    assert_eq!(
        f.read(|picker| picker.listing.shown_total),
        1,
        "a find under the chip counts its own rows within the chip's"
    );
    press(&mut f, "escape", None);
    assert_eq!(f.read(|picker| picker.listing.shown_total), 2);
}

#[gpui::test]
fn picker_filter_pastes_clean_text_with_both_platform_shortcuts(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    listed(&mut f, &["alpha.txt", "notes.txt"]);
    press(&mut f, "/", Some("/"));
    f.cx.update(|_, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
            "n\u{1}o\u{85}\nignored".into(),
        ));
    });
    f.cx.simulate_keystrokes("super-v shift-insert");
    assert_eq!(
        f.read(|picker| picker.find.owner.query().to_owned()),
        "nono"
    );
}

#[path = "find_selection_tests.rs"]
mod find_selection_tests;

#[gpui::test]
fn select_all_acts_on_the_standing_filter_after_the_line_commits(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d","multiple":true}"#, None);
    listed(&mut f, &["alpha.txt", "notes.txt", "nuts.txt", "zeta.md"]);
    press(&mut f, "/", Some("/"));
    press(&mut f, "a", Some("a"));
    answer(&mut f, 1, "a", "0");
    f.cx.simulate_keystrokes("ctrl-a");
    f.cx.run_until_parked();
    assert!(f.read(|picker| picker.find.owner.typing()));
    assert!(!f
        .listing
        .sent()
        .iter()
        .any(|line| line.contains(r#""c":"paths""#)));
    press(&mut f, "home", None);
    f.cx.simulate_keystrokes("ctrl-a");
    f.cx.run_until_parked();
    assert!(f
        .listing
        .sent()
        .iter()
        .any(|line| line == r#"{"c":"paths","rows":[0]}"#));
}

#[gpui::test]
fn reopening_filter_cancels_delayed_enter(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    listed(&mut f, &["alpha.txt", "notes.txt", "nuts.txt", "zeta.md"]);
    press(&mut f, "/", Some("/"));
    press(&mut f, "n", Some("n"));
    press(&mut f, "enter", None);
    press(&mut f, "/", Some("/"));
    answer(&mut f, 1, "n", "1,2");
    assert!(f.read(|picker| picker.find.owner.typing()));
    assert!(
        f.read(|picker| picker.find.enter_after.is_none() && picker.find.enter_window.is_none())
    );
    assert!(f.checks.sent().is_empty());
}

#[gpui::test]
fn clicking_a_filtered_row_commits_the_query_for_space(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d","multiple":true}"#, None);
    listed(&mut f, &["alpha.txt", "notes.txt", "nuts.txt", "zeta.md"]);
    press(&mut f, "/", Some("/"));
    press(&mut f, "n", Some("n"));
    answer(&mut f, 1, "n", "1,2");
    let bounds = f.cx.debug_bounds("pk2-listing").unwrap();
    f.cx.simulate_click(
        bounds.origin + gpui::point(gpui::px(80.), gpui::px(15.5)),
        Modifiers::none(),
    );
    assert!(!f.read(|picker| picker.find.owner.typing()));
    press(&mut f, "space", Some(" "));
    assert!(f
        .checks
        .sent()
        .iter()
        .any(|line| line.contains("/d/notes.txt")));
}
