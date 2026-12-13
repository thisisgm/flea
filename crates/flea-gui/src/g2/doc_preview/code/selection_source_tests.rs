use super::*;
use crate::g2::doc_preview::selection::tests::mounted::{
    clipboard, drag_points, endpoints, file, run,
};
use flea::ui_logic_doc_preview::code_view::Answer;
use std::{cell::RefCell, rc::Rc};

#[derive(Clone, Default)]
struct Host(Rc<RefCell<Vec<(String, Ask)>>>);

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
                assert!(matches!(view.selection_original, Some(None)));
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

fn formatted_reply(token: u64, first: usize, total: usize, rows: &[&str]) -> Reply {
    Reply {
        token,
        state: Answer::Formatted,
        first,
        total,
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
                cx.write_to_clipboard(gpui::ClipboardItem::new_string("pending".into()))
            });
            cx.simulate_keystrokes("ctrl-a ctrl-c");
            assert_eq!(clipboard(cx).as_deref(), Some("pending"));
            let (new, first) = *requests().last().unwrap();
            assert_eq!(first, 1);
            assert_ne!(new, old);
            view.update(cx, |view, cx| {
                view.reply(formatted_reply(old, 4, rows.len(), &rows[3..]), cx);
                assert_eq!(view.selection_fetch.map(|fetch| fetch.token), Some(new));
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
        view.selection_read = Some(cx.spawn(async |_, _| std::future::pending::<()>().await));
        view
    });
    view.update(cx, |view, _| {
        assert!(view.formatted_selection());
        assert!(view.selection_read.is_some());
        assert!(view.hold_selection_row(0));
        assert_eq!(view.selection.chunks[&0].text(), "{}\n");
    });
}
