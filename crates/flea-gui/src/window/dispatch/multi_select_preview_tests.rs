//! Issue 461: a multi-selection keeps the cursor row's live preview, and the footer counts and sizes the selection.
use super::super::{
    listing_pointer_tests::{click, row_point},
    previewtypes_fixture_tests::{answer, ask, field, file, local, meta, open, pump},
    test_shell::{land, row},
};
use crate::{
    state::Shell,
    window::{
        selection_preview::{readers::doc_lines, Kind, Subject},
        startup::View,
    },
};
use flea::protocol::RowFacts;
use gpui::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext};

const NAMES: [&str; 3] = ["one.rs", "two.rs", "three.rs"];

/// The production Shell in one view with its preview on, the rows landed and the folder's class answered.
fn mounted(
    cx: &mut TestAppContext,
    view: View,
    rows: Vec<RowFacts>,
) -> (Entity<Shell>, VisualTestContext, Vec<String>) {
    let (shell, mut cx) = open(cx, "/files");
    if view != View::Columns {
        cx.update(|window, cx| shell.update(cx, |shell, cx| shell.set_view(view, window, cx)));
        cx.simulate_keystrokes("alt-p");
    }
    land(&shell, &mut cx, "/files", rows, 1);
    let asks = local(&shell, &mut cx, "/files");
    (shell, cx, asks)
}

fn sources() -> Vec<RowFacts> {
    NAMES
        .iter()
        .map(|name| file(name, "text-x-rust", "Rust source code", 0o100644))
        .collect()
}

/// Answer the preview's own asks for `name`, whose one line of text is that name.
fn deliver(shell: &Entity<Shell>, cx: &mut VisualTestContext, asks: &[String], name: &str) {
    let code = ask(asks, "code");
    assert!(
        code.contains(&format!(r#""path":"/files/{name}""#)),
        "the preview asks for the cursor row: {code}"
    );
    meta(shell, cx, asks, r#","lines":1"#);
    answer(
        shell,
        cx,
        &format!(
            r#"{{"t":"code","token":{},"slot":"column","state":"plain","first":1,"total":1,"lines":[[0,"{name}"]]}}"#,
            field(code, "token")
        ),
    );
    pump(cx);
}

/// The drawn frame's row, kind, generation and text.
fn drawn(shell: &Entity<Shell>, cx: &VisualTestContext) -> (String, Kind, u64, Vec<String>) {
    shell.read_with(cx, |shell, cx| {
        let preview = shell.selection_preview(0).unwrap().read(cx);
        assert!(preview.visible, "the preview stays up");
        assert!(preview.pending.is_none(), "no load is left behind");
        let frame = preview.drawn.as_ref().unwrap();
        (
            frame.subject.row.name.clone(),
            frame.kind,
            frame.generation,
            doc_lines(frame, cx),
        )
    })
}

/// The named row's own text is on screen; the answer is the frame's generation.
fn shows(shell: &Entity<Shell>, cx: &VisualTestContext, name: &str) -> u64 {
    let (row, kind, generation, text) = drawn(shell, cx);
    assert_eq!((row.as_str(), kind), (name, Kind::Code));
    assert_eq!(text, [name]);
    generation
}

fn selected(shell: &Entity<Shell>, cx: &VisualTestContext) -> Vec<usize> {
    shell.read_with(cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().selected.clone()
    })
}

fn footer(shell: &Entity<Shell>, cx: &VisualTestContext) -> String {
    shell.read_with(cx, |shell, cx| {
        let footer = shell.surfaces[0].footer.as_ref().unwrap();
        footer.read(cx).counts.to_string()
    })
}

fn loads(asks: &[String]) -> usize {
    asks.iter()
        .filter(|line| line.contains(r#""c":"meta""#) || line.contains(r#""c":"code""#))
        .count()
}

#[gpui::test]
fn extending_a_selection_previews_each_cursor_row_in_every_view(cx: &mut TestAppContext) {
    for (view, extend, back) in [
        (View::Columns, "shift-down", "up"),
        (View::List, "shift-down", "up"),
        (View::Grid, "shift-right", "left"),
    ] {
        let (shell, mut cx, asks) = mounted(cx, view, sources());
        deliver(&shell, &mut cx, &asks, "one.rs");
        shows(&shell, &cx, "one.rs");
        assert_eq!(footer(&shell, &cx), "3 items", "{view:?}");

        for (name, marks, counts) in [
            ("two.rs", vec![0, 1], "2 of 3 selected \u{b7} 1.2 kB"),
            ("three.rs", vec![0, 1, 2], "3 of 3 selected \u{b7} 1.8 kB"),
        ] {
            cx.simulate_keystrokes(extend);
            let asks = pump(&mut cx);
            deliver(&shell, &mut cx, &asks, name);
            shows(&shell, &cx, name);
            assert_eq!(selected(&shell, &cx), marks, "{view:?}");
            assert_eq!(footer(&shell, &cx), counts, "{view:?}");
        }

        let kept = shows(&shell, &cx, "three.rs");
        cx.simulate_keystrokes("escape");
        let asks = pump(&mut cx);
        assert!(selected(&shell, &cx).is_empty(), "{view:?}");
        assert_eq!(footer(&shell, &cx), "3 items", "{view:?}");
        assert_eq!(shows(&shell, &cx, "three.rs"), kept, "{view:?}");
        assert_eq!(loads(&asks), 0, "clearing the marks reloads nothing");

        cx.simulate_keystrokes(back);
        let asks = pump(&mut cx);
        deliver(&shell, &mut cx, &asks, "two.rs");
        shows(&shell, &cx, "two.rs");
        shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
    }
}

#[gpui::test]
fn marking_rows_with_v_never_reloads_the_cursor_preview(cx: &mut TestAppContext) {
    let (shell, mut cx, asks) = mounted(cx, View::Columns, sources());
    deliver(&shell, &mut cx, &asks, "one.rs");
    cx.simulate_keystrokes("v down");
    let asks = pump(&mut cx);
    deliver(&shell, &mut cx, &asks, "two.rs");
    let kept = shows(&shell, &cx, "two.rs");

    for (keys, marks) in [("v", vec![0, 1]), ("v", vec![0]), ("ctrl-a", vec![0, 1, 2])] {
        cx.simulate_keystrokes(keys);
        let asks = pump(&mut cx);
        assert_eq!(selected(&shell, &cx), marks, "{keys}");
        assert_eq!(shows(&shell, &cx, "two.rs"), kept, "{keys}");
        assert_eq!(loads(&asks), 0, "{keys} reads nothing again: {asks:?}");
    }
    assert_eq!(footer(&shell, &cx), "3 of 3 selected \u{b7} 1.8 kB");
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn a_ctrl_click_previews_the_clicked_row_and_a_plain_click_leaves_one(cx: &mut TestAppContext) {
    let (shell, mut cx, asks) = mounted(cx, View::List, sources());
    deliver(&shell, &mut cx, &asks, "one.rs");
    let press = |cx: &mut VisualTestContext, at: usize, modifiers: Modifiers| {
        let at = row_point(&shell, cx, at);
        click(&shell, cx, at, MouseButton::Left, 1, modifiers);
        pump(cx)
    };
    let asks = press(&mut cx, 2, Modifiers::control());
    deliver(&shell, &mut cx, &asks, "three.rs");
    shows(&shell, &cx, "three.rs");
    assert_eq!(selected(&shell, &cx), [0, 2]);
    assert_eq!(footer(&shell, &cx), "2 of 3 selected \u{b7} 1.2 kB");

    let asks = press(&mut cx, 1, Modifiers::none());
    deliver(&shell, &mut cx, &asks, "two.rs");
    shows(&shell, &cx, "two.rs");
    assert_eq!(selected(&shell, &cx), [1]);
    assert_eq!(footer(&shell, &cx), "1 of 3 selected \u{b7} 600 B");
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn a_folder_under_the_cursor_of_a_multi_selection_shows_as_it_does_alone(cx: &mut TestAppContext) {
    let rows = vec![sources().remove(0), row("photos", true)];
    let (shell, mut cx, asks) = mounted(cx, View::List, rows);
    deliver(&shell, &mut cx, &asks, "one.rs");
    cx.simulate_keystrokes("shift-down");
    pump(&mut cx);
    assert_eq!(selected(&shell, &cx), [0, 1]);
    let (name, kind, ..) = drawn(&shell, &cx);
    assert_eq!((name.as_str(), kind), ("photos", Kind::Folder));
    assert!(cx.debug_bounds("list-preview-folder").is_some());
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(
            Subject::for_pane(host, View::Columns).is_none(),
            "Columns lists the folder in its last track instead"
        );
    });
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
