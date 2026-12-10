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
