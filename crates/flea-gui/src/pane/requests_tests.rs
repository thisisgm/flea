use super::{Held, Requests, RowFacts};

#[test]
fn initial_window_holds_at_its_exclusive_end_then_retires_on_overrun() {
    let held = Held {
        listing: 1,
        total: 50,
        start: 10,
        rows: vec![RowFacts::default(); 20],
    };
    let mut requests = Requests {
        initial_first: Some(10),
        ..Default::default()
    };
    assert!(requests.hold_initial_window(&held, 10, 30));
    assert!(!requests.hold_initial_window(&held, 10, 31));
    assert!(!requests.hold_initial_window(&held, 10, 30));
}

#[test]
fn fling_lookahead_biases_both_directions_without_widening_the_window() {
    let mut requests = super::Requests::default();
    let held = crate::list::pane::Held {
        listing: 1,
        start: 300,
        total: 1_000,
        rows: vec![flea::protocol::RowFacts::default(); 320],
    };
    assert!(requests.wanted_scrolling(&held, 470, 20, false).is_none());
    let down = requests.wanted_scrolling(&held, 525, 20, true).unwrap();
    assert_eq!((down.start, down.count), (450, 320));
    assert!(requests.wanted_scrolling(&held, 545, 20, true).is_none());
    requests.cancel();
    let up = requests.wanted_scrolling(&held, 385, 20, true).unwrap();
    assert_eq!((up.start, up.count), (160, 320));
    requests.cancel();
    assert!(requests.wanted_scrolling(&held, 385, 20, false).is_none());
}
