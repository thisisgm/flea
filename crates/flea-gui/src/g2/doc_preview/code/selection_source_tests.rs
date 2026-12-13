use super::*;
use crate::g2::doc_preview::selection::tests::mounted::{clipboard, drag_points, endpoints, run};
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
    let source = ["{", "  \"one\": 1,", "  \"two\": 2", "}"];
    run(
        |_, cx| {
            let mut view = super::super::vf4_tests::view(false);
            view.set_host(Some(Box::new(host.clone())), cx);
            view.set_subject("/fixture/source.json", 21, false, None, cx);
            view.set_active(true, cx);
            let token = 100;
            view.lines.sent(token);
            view.reply(
                Reply {
                    token,
                    state: Answer::Styled,
                    first: 1,
                    total: 4,
                    lines: vec![vec![(0, source[0].into())], vec![(1, source[1].into())]],
                },
                cx,
            );
            assert!(!view.same_selection_source(r#"{"one":1,"two":2}"#));
            view.selection_original = Some(None);
            view
        },
        |view, cx| {
            let (start, end) = view.read_with(cx, |view, _| endpoints(&view.selection));
            drag_points(start, end, cx);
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
                        state: Answer::Styled,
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
