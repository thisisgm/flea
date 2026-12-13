use super::tests::{formatted_reply, Host};
use super::*;
use crate::{
    g2::doc_preview::selection::tests::mounted::{clipboard, file},
    window::dispatch::test_shell::open_root,
};
use gpui::{AppContext, ClipboardItem, VisualTestContext};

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

#[gpui::test]
fn formatted_json_copy_checks_source_revision_with_unchanged_closing_brace(
    app: &mut gpui::TestAppContext,
) {
    let (shell, cx) = open_root(app, "omarchy");
    let footer = |cx: &mut VisualTestContext| {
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
    };
    for (changed, scrolled) in [(false, false), (true, false), (true, true)] {
        let (_fixture, path) = file(OLD.as_bytes());
        let host = Host::default();
        let view = cx.update(|window, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string("sentinel".into()));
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
            view.update(cx, |view, cx| {
                view.lines.sent(102);
                view.reply(reply(102, 4, &["}"], "rev-v2"), cx);
            });
        }
        cx.simulate_keystrokes("ctrl-a ctrl-c");
        assert_eq!(clipboard(cx).as_deref(), Some("sentinel"));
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
            view.update(cx, |view, cx| view.reply(reply(token, 3, rows, rev), cx));
        }
        cx.run_until_parked();
        if changed {
            assert_eq!(clipboard(cx).as_deref(), Some("sentinel"));
            assert_eq!(footer(cx), MESSAGE);
            view.read_with(cx, |view, _| {
                assert!(!view.selection.chunks.contains_key(&2))
            });
            shell.update(cx, |shell, cx| shell.status_note("New notice", cx));
            assert_eq!(footer(cx), "New notice");
            cx.simulate_keystrokes("ctrl-c");
            cx.run_until_parked();
            assert_eq!(clipboard(cx).as_deref(), Some("sentinel"));
            assert_eq!(footer(cx), MESSAGE);
        } else {
            assert_eq!(
                clipboard(cx).as_deref(),
                Some("{\n  \"one\": 1,\n  \"two\": 2\n}\n")
            );
            assert!(footer(cx).is_empty());
        }
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(footer(cx).is_empty());
        view.read_with(cx, |view, _| assert!(view.selection.range().is_none()));
    }
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}
