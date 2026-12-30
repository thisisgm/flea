use super::*;
use crate::g2::doc_preview::selection::tests::mounted::{
    clipboard, drag_points, endpoints, file, run,
};
use flea::ui_logic_doc_preview::code_view::Answer;
use std::{cell::RefCell, rc::Rc};

#[derive(Clone, Default)]
pub(super) struct Host(pub(super) Rc<RefCell<Vec<(String, Ask)>>>);

impl super::super::CodeHost for Host {
    fn ask_code(&self, slot: &str, ask: &Ask) -> u64 {
        let mut asks = self.0.borrow_mut();
        asks.push((slot.to_owned(), ask.clone()));
        asks.len() as u64
    }
}

#[test]
fn formatted_json_fetches_missing_display_rows_and_writes_waiting_copy() {
    let host = Host::default();
    let (_fixture, path) = file(br#"{"one":1,"two":2}"#);
    assert_eq!(read(&path, 17).as_deref(), Some(r#"{"one":1,"two":2}"#));
    let source = ["{", "  \"one\": 1,", "  \"two\": 2", "}"];
    run(
        |_, cx| {
            let mut view = super::super::vf4_tests::view(false);
            view.set_host(Some(Box::new(host.clone())), cx);
            view.set_subject(&path, 17, false, None, cx);
            view.set_active(true, cx);
            let token = 100;
            view.lines.sent(token);
            view.reply(
                Reply {
                    token,
                    state: Answer::Formatted,
                    first: 1,
                    total: 4,
                    rev: None,
                    lines: vec![vec![(0, source[0].into())], vec![(1, source[1].into())]],
                },
                cx,
            );
            view.lines.sent(101);
            view.reply(formatted_reply(101, 4, 4, &source[3..]), cx);
            view
        },
        |view, cx| {
            let (start, _) = view.read_with(cx, |view, _| endpoints(&view.selection));
            let end = view.read_with(cx, |view, _| {
                let span = &view.selection.spans[1];
                gpui::point(span.bounds.right(), span.bounds.center().y)
            });
            drag_points(start, end, cx);
            cx.run_until_parked();
            view.read_with(cx, |view, _| {
                assert!(view.selection.lines.is_none());
                assert!(view.selection.chunks[&3].text().ends_with('\n'));
            });
            cx.simulate_keystrokes("ctrl-c");
            assert_eq!(clipboard(cx).as_deref(), Some("{\n  \"one\": 1,"));
            cx.simulate_keystrokes("ctrl-a ctrl-c");
            let (token, ask) = {
                let asks = host.0.borrow();
                let (idx, (_, ask)) = asks
                    .iter()
                    .enumerate()
                    .find(|(_, (slot, _))| slot == "look:selection")
                    .expect("selection uses independent slot");
                (idx as u64 + 1, ask.clone())
            };
            assert_eq!((ask.first, ask.count), (3, 2));
            view.update(cx, |view, cx| {
                view.reply(
                    Reply {
                        token,
                        state: Answer::Formatted,
                        first: 3,
                        total: 4,
                        rev: None,
                        lines: source[2..]
                            .iter()
                            .map(|line| vec![(0, (*line).into())])
                            .collect(),
                    },
                    cx,
                )
            });
            assert_eq!(clipboard(cx), Some(format!("{}\n", source.join("\n"))));
            cx.simulate_keystrokes("escape");
            view.read_with(cx, |view, _| assert!(view.selection.range().is_none()));
        },
    );
}

pub(super) fn formatted_reply(token: u64, first: usize, total: usize, rows: &[&str]) -> Reply {
    Reply {
        token,
        state: Answer::Formatted,
        first,
        total,
        rev: None,
        lines: rows.iter().map(|line| vec![(0, (*line).into())]).collect(),
    }
}

#[test]
fn r2_formatted_select_all_restarts_before_delayed_drag_reply() {
    let (_fixture, path) = file(br#"{"a":1,"b":2,"c":3,"d":4}"#);
    let host = Host::default();
    let rows = [
        "{",
        "  \"a\": 1,",
        "  \"b\": 2,",
        "  \"c\": 3,",
        "  \"d\": 4",
        "}",
    ];
    run(
        |_, cx| {
            let mut view = super::super::vf4_tests::view(false);
            view.set_host(Some(Box::new(host.clone())), cx);
            view.set_subject(&path, 25, false, None, cx);
            view.set_active(true, cx);
            view.top = 2;
            view.lines.sent(100);
            view.reply(formatted_reply(100, 3, rows.len(), &rows[2..3]), cx);
            view.lines.sent(101);
            view.reply(formatted_reply(101, 5, rows.len(), &rows[4..]), cx);
            view
        },
        |view, cx| {
            let (start, end) = view.read_with(cx, |view, _| {
                assert!(view.lines.row(1).is_none());
                endpoints(&view.selection)
            });
            drag_points(start, end, cx);
            cx.run_until_parked();
            let requests = || {
                host.0
                    .borrow()
                    .iter()
                    .enumerate()
                    .filter(|(_, (slot, _))| slot == "look:selection")
                    .map(|(i, (_, ask))| (i as u64 + 1, ask.first))
                    .collect::<Vec<_>>()
            };
            let (old, first) = requests()[0];
            assert_eq!(first, 4);
            cx.update(|_, cx| {
                cx.write_clipboard(
                    gpui::ClipboardKind::Standard,
                    gpui::ClipboardItem::new_string("pending".into()),
                )
            });
            cx.simulate_keystrokes("ctrl-a ctrl-c");
            assert_eq!(clipboard(cx).as_deref(), Some("pending"));
            let (new, first) = *requests().last().unwrap();
            assert_eq!(first, 1);
            assert_ne!(new, old);
            view.update(cx, |view, cx| {
                view.reply(formatted_reply(old, 4, rows.len(), &rows[3..]), cx);
                assert_eq!(
                    view.selection_source.fetch.map(|fetch| fetch.token),
                    Some(new)
                );
                view.reply(formatted_reply(new, 1, rows.len(), &rows), cx);
            });
            assert_eq!(clipboard(cx), Some(format!("{}\n", rows.join("\n"))));
        },
    );
}

#[gpui::test]
fn r3_formatted_last_row_keeps_newline_while_raw_read_is_pending(cx: &mut gpui::TestAppContext) {
    let view = cx.new(|cx| {
        let mut view = super::super::vf4_tests::view(false);
        view.lines.set_subject("test.json", false, None);
        view.lines.active = true;
        view.lines.sent(1);
        assert!(view.lines.answered(formatted_reply(1, 1, 1, &["{}"])));
        view.selection_source.read =
            Some(cx.spawn(async |_, _| std::future::pending::<()>().await));
        view
    });
    view.update(cx, |view, _| {
        assert!(view.formatted_selection());
        assert!(view.selection_source.read.is_some());
        assert!(view.hold_selection_row(0));
        assert_eq!(view.selection.chunks[&0].text(), "{}\n");
    });
}

const OLD: &str = "old one\nold two\nold three\n";
const NEW: &str = "new one\nnew two\nnew three\n";

fn plain_view(path: &str, host: &Host, cx: &mut Context<CodeView>) -> CodeView {
    let mut view = super::super::vf4_tests::view(false);
    view.set_host(Some(Box::new(host.clone())), cx);
    view.set_subject(path, OLD.len() as u64, false, None, cx);
    view.set_active(true, cx);
    for (token, first, text) in [(100, 1, "old one"), (101, 3, "old three")] {
        view.lines.sent(token);
        view.reply(
            Reply {
                token,
                state: Answer::Plain,
                first,
                total: 3,
                rev: None,
                lines: vec![vec![(0, text.into())]],
            },
            cx,
        );
    }
    view
}

fn edit(path: &str, text: &str) {
    std::fs::write(path, text).expect("rewrite fixture");
}

fn no_selection_ask(host: &Host) {
    assert!(host
        .0
        .borrow()
        .iter()
        .all(|(slot, _)| slot != "look:selection"));
}

fn first_row(view: &CodeView) -> (gpui::Point<gpui::Pixels>, gpui::Point<gpui::Pixels>) {
    let span = &view.selection.spans[0];
    let y = span.bounds.center().y;
    (
        gpui::point(span.bounds.left(), y),
        gpui::point(span.bounds.right(), y),
    )
}

#[test]
fn changed_disk_select_all_rebuilds_and_new_drag_uses_displayed_version() {
    let (_file, path) = file(OLD.as_bytes());
    let host = Host::default();
    run(
        |_, cx| plain_view(&path, &host, cx),
        |view, cx| {
            edit(&path, NEW);
            let (start, end) = view.read_with(cx, |view, _| first_row(view));
            drag_points(start, end, cx);
            cx.simulate_keystrokes("ctrl-a ctrl-c");
            cx.run_until_parked();
            assert_eq!(clipboard(cx).as_deref(), Some(NEW));

            drag_points(start, end, cx);
            cx.simulate_keystrokes("ctrl-c");
            cx.run_until_parked();
            assert_eq!(clipboard(cx).as_deref(), Some("old one"));
            view.read_with(cx, |view, _| assert!(view.selection.lines.is_none()));

            edit(&path, "latest\n");
            cx.simulate_keystrokes("ctrl-a ctrl-c");
            cx.run_until_parked();
            assert_eq!(clipboard(cx).as_deref(), Some("latest\n"));
            no_selection_ask(&host);
        },
    );
}

#[test]
fn changed_disk_partial_drag_blocks_missing_rows_and_new_press_unblocks() {
    let (_file, path) = file(OLD.as_bytes());
    let host = Host::default();
    run(
        |_, cx| plain_view(&path, &host, cx),
        |view, cx| {
            edit(&path, NEW);
            let (start, end) = view.read_with(cx, |view, _| endpoints(&view.selection));
            drag_points(start, end, cx);
            cx.simulate_keystrokes("ctrl-c");
            cx.run_until_parked();
            assert_eq!(clipboard(cx), None);
            view.read_with(cx, |view, _| {
                assert!(view.selection_source.copy_changed);
                assert!(view.selection.text().is_none());
            });
            let (start, end) = view.read_with(cx, |view, _| first_row(view));
            drag_points(start, end, cx);
            cx.simulate_keystrokes("ctrl-c");
            cx.run_until_parked();
            assert_eq!(clipboard(cx).as_deref(), Some("old one"));
            view.read_with(cx, |view, _| assert!(!view.selection_source.copy_changed));
            no_selection_ask(&host);
        },
    );
}

#[test]
fn appended_disk_text_supplies_missing_rows_and_expands_select_all() {
    let (_file, path) = file(OLD.as_bytes());
    let host = Host::default();
    run(
        |_, cx| plain_view(&path, &host, cx),
        |view, cx| {
            let grown = format!("{OLD}appended\n");
            edit(&path, &grown);
            let (start, end) = view.read_with(cx, |view, _| endpoints(&view.selection));
            drag_points(start, end, cx);
            cx.simulate_keystrokes("ctrl-c");
            cx.run_until_parked();
            assert_eq!(clipboard(cx).as_deref(), Some(OLD.trim_end()));
            cx.simulate_keystrokes("ctrl-a ctrl-c");
            cx.run_until_parked();
            assert_eq!(clipboard(cx).as_deref(), Some(grown.as_str()));
            no_selection_ask(&host);
        },
    );
}

#[gpui::test]
fn formatted_copy_rejects_changed_total_and_overlap_with_owned_notice(
    app: &mut gpui::TestAppContext,
) {
    use crate::window::dispatch::test_shell::open_root;
    const MESSAGE: &str = "File changed on disk; copy was not made.";

    let (shell, mut cx) = open_root(app, "omarchy");
    let host = Host::default();
    let view = cx.update(|window, cx| {
        cx.new(|cx| {
            let mut view = plain_view("fixture.json", &host, cx);
            view.lines.answer = Answer::Formatted;
            view.selection_source.footer.mount(window, cx);
            view
        })
    });
    for (total, last) in [(4, "old three"), (3, "new three")] {
        cx.update(|window, cx| {
            view.update(cx, |view, cx| view.select_all_text(window, cx));
        });
        cx.simulate_keystrokes("ctrl-c");
        view.update(&mut cx, |view, cx| {
            let token = view
                .selection_source
                .fetch
                .expect("selection request")
                .token;
            view.reply(formatted_reply(token, 2, total, &["new two", last]), cx);
            assert!(view.selection_source.copy_changed);
            assert!(!view.selection.chunks.contains_key(&1));
        });
        cx.run_until_parked();
        let footer = |cx: &mut gpui::VisualTestContext| {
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
        assert_eq!(clipboard(&mut cx), None);
        assert_eq!(footer(&mut cx), MESSAGE);
        shell.update(&mut cx, |shell, cx| shell.status_note("New notice", cx));
        cx.simulate_keystrokes("ctrl-c");
        cx.run_until_parked();
        assert_eq!(footer(&mut cx), MESSAGE);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(footer(&mut cx).is_empty());
    }
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
