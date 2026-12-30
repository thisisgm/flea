use super::tests::{formatted_reply, Host};
use super::*;
use crate::{
    g2::{
        doc_preview::selection::tests::mounted::{clipboard, drag_points, endpoints, file},
        quick_look_overlay::doc::View,
    },
    state::Shell,
    window::dispatch::test_shell::{land, open_root},
};
use flea::{protocol::RowFacts, ui_logic_doc_preview::code_view::Answer};
use gpui::{AppContext, ClipboardItem, Entity, VisualTestContext};

const OLD: &str = r#"{"one":1,"two":2}"#;
const NEW: &str = r#"{"one":9,"two":8}"#;
const OLD_TAIL: [&str; 2] = ["  \"two\": 2", "}"];
const NEW_TAIL: [&str; 2] = ["  \"two\": 8", "}"];
const MESSAGE: &str = "File changed on disk; copy was not made.";

fn reply(token: u64, first: usize, rows: &[&str], rev: &str) -> Reply {
    Reply {
        rev: Some(rev.into()),
        ..formatted_reply(token, first, 4, rows)
    }
}

fn footer(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    shell.update(cx, |shell, cx| {
        shell
            .footer(cx)
            .read(cx)
            .message_line()
            .read(cx)
            .drawn()
            .primary
            .to_string()
    })
}

fn set_clipboard_sentinel(cx: &mut VisualTestContext) {
    cx.update(|_, cx| {
        cx.write_clipboard(
            gpui::ClipboardKind::Standard,
            ClipboardItem::new_string("sentinel".into()),
        )
    });
}

#[gpui::test]
fn formatted_json_copy_checks_source_revision_with_unchanged_closing_brace(
    app: &mut gpui::TestAppContext,
) {
    let (shell, mut cx) = open_root(app, "omarchy");
    for (changed, scrolled) in [(false, false), (true, false), (true, true)] {
        let (_fixture, path) = file(OLD.as_bytes());
        let host = Host::default();
        let view = cx.update(|window, cx| {
            cx.write_clipboard(
                gpui::ClipboardKind::Standard,
                ClipboardItem::new_string("sentinel".into()),
            );
            cx.new(|cx| {
                let mut view = super::super::vf4_tests::view(false);
                view.set_host(Some(Box::new(host.clone())), cx);
                view.set_subject(&path, OLD.len() as u64, false, None, cx);
                view.set_active(true, cx);
                view.lines.sent(100);
                view.reply(reply(100, 1, &["{", "  \"one\": 1,"], "rev-v1"), cx);
                view.lines.sent(101);
                view.reply(reply(101, 4, &["}"], "rev-v1"), cx);
                view.selection_source.footer.mount(window, cx);
                view.selection
                    .all(Position { chunk: 0, byte: 1 }, window, cx);
                view.arm_selection(window, cx);
                view
            })
        });
        if changed {
            std::fs::write(&path, NEW).expect("rewrite JSON fixture");
        }
        if scrolled {
            view.update(&mut cx, |view, cx| {
                view.lines.sent(102);
                view.reply(reply(102, 4, &["}"], "rev-v2"), cx);
            });
        }
        cx.simulate_keystrokes("ctrl-a ctrl-c");
        assert_eq!(clipboard(&mut cx).as_deref(), Some("sentinel"));
        let asks = host.0.borrow();
        let selection_ask = asks
            .iter()
            .enumerate()
            .find(|(_, (slot, _))| slot == "look:selection");
        if scrolled {
            assert!(selection_ask.is_none());
        } else {
            let (index, (_, ask)) = selection_ask.expect("selection request");
            assert_eq!((ask.first, ask.count), (3, 2));
            assert_eq!(ask.source, Source::Path(path));
            let token = index as u64 + 1;
            drop(asks);
            let (rows, rev) = if changed {
                (&NEW_TAIL, "rev-v2")
            } else {
                (&OLD_TAIL, "rev-v1")
            };
            view.update(&mut cx, |view, cx| {
                view.reply(reply(token, 3, rows, rev), cx)
            });
        }
        cx.run_until_parked();
        if changed {
            assert_eq!(clipboard(&mut cx).as_deref(), Some("sentinel"));
            assert_eq!(footer(&shell, &mut cx), MESSAGE);
            view.read_with(&cx, |view, _| {
                assert!(!view.selection.chunks.contains_key(&2))
            });
            shell.update(&mut cx, |shell, cx| shell.status_note("New notice", cx));
            assert_eq!(footer(&shell, &mut cx), "New notice");
            cx.simulate_keystrokes("ctrl-c");
            cx.run_until_parked();
            assert_eq!(clipboard(&mut cx).as_deref(), Some("sentinel"));
            assert_eq!(footer(&shell, &mut cx), MESSAGE);
        } else {
            assert_eq!(
                clipboard(&mut cx).as_deref(),
                Some("{\n  \"one\": 1,\n  \"two\": 2\n}\n")
            );
            assert!(footer(&shell, &mut cx).is_empty());
        }
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(footer(&shell, &mut cx).is_empty());
        view.read_with(&cx, |view, _| assert!(view.selection.range().is_none()));
    }
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

fn open_code(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    name: &str,
    size: usize,
) -> Entity<CodeView> {
    land(
        shell,
        cx,
        "/files",
        vec![RowFacts {
            name: name.into(),
            icon: "text-plain".into(),
            mode: 0o100644,
            size: size as u64,
            ..RowFacts::default()
        }],
        1,
    );
    cx.update(|window, cx| {
        shell.update(
            cx,
            |shell, cx| assert!(shell.open_quick_look(0, window, cx)),
        );
    });
    shell.read_with(cx, |shell, cx| {
        let look = shell.quick_look.as_ref().expect("open Quick Look");
        let body = &look.view.read(cx).subject().expect("text subject").body;
        match &body.doc().expect("text document").view {
            View::Code(code) => code.clone(),
            _ => panic!("expected text preview"),
        }
    })
}

#[gpui::test]
fn plain_drag_rejects_mixed_viewport_revisions_and_select_all_reads_disk(
    app: &mut gpui::TestAppContext,
) {
    const ORIGINAL: &str = "old one\nold two\nold three\nold four\n";
    const CHANGED: &str = "new one\nnew two\nnew three\nnew four\n";
    let (_fixture, path) = file(ORIGINAL.as_bytes());
    let (shell, mut cx) = open_root(app, "omarchy");
    let view = open_code(&shell, &mut cx, "note.txt", ORIGINAL.len());
    view.update(&mut cx, |view, cx| {
        view.set_subject(&path, ORIGINAL.len() as u64, false, None, cx);
        view.lines.sent(100);
        view.reply(
            Reply {
                state: Answer::Plain,
                ..reply(100, 1, &["old one", "old two", "old three"], "rev-v1")
            },
            cx,
        );
        assert!(view.lines.row(4).is_none());
    });
    std::fs::write(&path, CHANGED).expect("rewrite text fixture");
    view.update(&mut cx, |view, cx| {
        view.lines.sent(101);
        view.reply(
            Reply {
                state: Answer::Plain,
                ..reply(101, 4, &["new four"], "rev-v2")
            },
            cx,
        );
        assert!(view.lines.rev_changed);
        assert!((1..=4).all(|line| view.lines.row(line).is_some()));
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
    set_clipboard_sentinel(&mut cx);
    let (start, end) = view.read_with(&cx, |view, _| endpoints(&view.selection));
    drag_points(start, end, &mut cx);
    cx.simulate_keystrokes("ctrl-c");
    cx.run_until_parked();
    assert_eq!(clipboard(&mut cx).as_deref(), Some("sentinel"));
    view.read_with(&cx, |view, _| {
        let range = view.selection.range().expect("drag selection");
        assert_eq!((range.start.chunk, range.end.chunk), (0, 3));
        assert_ne!(range.end.byte, usize::MAX);
        assert!(view.selection_source.copy_changed);
    });
    assert_eq!(footer(&shell, &mut cx), MESSAGE);
    shell.update(&mut cx, |shell, cx| shell.status_note("New notice", cx));
    assert_eq!(footer(&shell, &mut cx), "New notice");
    cx.simulate_keystrokes("ctrl-c");
    cx.run_until_parked();
    assert_eq!(clipboard(&mut cx).as_deref(), Some("sentinel"));
    assert_eq!(footer(&shell, &mut cx), MESSAGE);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(footer(&shell, &mut cx).is_empty());
    view.read_with(&cx, |view, _| assert!(view.selection.range().is_none()));
    cx.simulate_keystrokes("ctrl-a ctrl-c");
    cx.run_until_parked();
    assert_eq!(clipboard(&mut cx).as_deref(), Some(CHANGED));
    assert!(footer(&shell, &mut cx).is_empty());
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn formatted_copy_rejects_matching_fetch_after_viewport_revision_changes(
    app: &mut gpui::TestAppContext,
) {
    let (_fixture, path) = file(OLD.as_bytes());
    let (shell, mut cx) = open_root(app, "omarchy");
    let view = open_code(&shell, &mut cx, "note.json", OLD.len());
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.set_host(Some(Box::<Host>::default()), cx);
            view.set_subject(&path, OLD.len() as u64, false, None, cx);
            view.lines.sent(100);
            view.reply(reply(100, 1, &["{", "  \"one\": 1,"], "rev-v1"), cx);
            view.selection_source.footer.mount(window, cx);
            view.select_all_text(window, cx);
        });
    });
    set_clipboard_sentinel(&mut cx);
    cx.simulate_keystrokes("ctrl-c");
    std::fs::write(&path, NEW).expect("rewrite JSON fixture");
    view.update(&mut cx, |view, cx| {
        let fetch = view
            .selection_source
            .fetch
            .expect("in-flight selection fetch");
        assert!(!view.lines.rev_changed);
        view.lines.sent(101);
        view.reply(reply(101, 4, &["}"], "rev-v2"), cx);
        assert!(view.lines.rev_changed);
        assert_eq!(
            view.selection_source.fetch.map(|fetch| fetch.token),
            Some(fetch.token)
        );
        let pending = reply(fetch.token, 3, &OLD_TAIL, "rev-v1");
        assert_eq!(pending.rev, view.lines.rev);
        assert_eq!(pending.total, view.lines.total);
        view.reply(pending, cx);
        assert!(view.selection_source.fetch.is_none());
        assert!(view.selection_source.copy_changed);
        assert!(!view.selection.chunks.contains_key(&2));
    });
    cx.run_until_parked();
    assert_eq!(clipboard(&mut cx).as_deref(), Some("sentinel"));
    assert_eq!(footer(&shell, &mut cx), MESSAGE);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(footer(&shell, &mut cx).is_empty());
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
