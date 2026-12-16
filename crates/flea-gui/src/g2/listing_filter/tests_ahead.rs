//! The standing query asked ahead of a re-read's commit: its answer lands with the new numbering, or gives way.
use super::filter::{Asked, Filter, PaneSeam, Refused};
use super::wire::Answer;

struct Stub {
    listing: usize,
    cursor: Option<usize>,
    marks: Vec<usize>,
}

impl PaneSeam for Stub {
    fn listing(&self) -> usize {
        self.listing
    }
    fn total(&self) -> usize {
        12
    }
    fn cursor(&self) -> Option<usize> {
        self.cursor
    }
    fn set_cursor(&mut self, row: usize) {
        self.cursor = Some(row);
    }
    fn show_view(&mut self, _: usize) {}
    fn selected(&self) -> Vec<usize> {
        self.marks.clone()
    }
    fn unmark(&mut self, rows: &[usize]) {
        self.marks.retain(|row| !rows.contains(row));
    }
    fn mark(&mut self, rows: &[usize]) {
        self.marks.extend_from_slice(rows);
    }
    fn focus_list(&mut self) {}
    fn refill(&mut self) {}
}

fn answer(asked: &Asked, listing: usize, rows: &[usize]) -> Answer {
    Answer {
        id: asked.id,
        query: asked.query.clone(),
        listing,
        total: 12,
        exact: Some(rows.to_vec()),
        close: Vec::new(),
    }
}

/// A filter standing on numbering 1 with rows 3 and 5 drawn, the cursor on 3 and both marked.
fn standing() -> (Filter, Stub) {
    let mut pane = Stub {
        listing: 1,
        cursor: Some(3),
        marks: Vec::new(),
    };
    let mut filter = Filter::default();
    let asked = filter.typed("n", &mut pane).expect("the key asks");
    filter
        .receive(answer(&asked, 1, &[3, 5]), &mut pane)
        .unwrap();
    pane.marks = vec![3, 5];
    (filter, pane)
}

#[test]
fn an_answer_ahead_waits_for_its_numbering_and_lands_with_it() {
    let (mut filter, mut pane) = standing();
    let asked = filter.ask_ahead(2).expect("the ready numbering is asked");
    assert_eq!((asked.listing, asked.query.as_str()), (2, "n"));
    assert_eq!(filter.ask_ahead(2), None, "asked once");
    assert_eq!(
        filter.ahead_settled(),
        None,
        "nothing settled while it is out"
    );
    filter.receive(answer(&asked, 2, &[4]), &mut pane).unwrap();
    assert_eq!(filter.ahead_settled(), Some(2));
    assert_eq!(
        filter.shown(1),
        Some(&[3, 5][..]),
        "the committed numbering keeps its rows"
    );
    assert_eq!((pane.cursor, pane.marks.clone()), (Some(3), vec![3, 5]));
    pane.listing = 2;
    assert_eq!(
        filter.renumbered(&mut pane),
        None,
        "the answer in hand asks nothing"
    );
    assert_eq!(filter.shown(2), Some(&[4][..]));
    assert_eq!(
        pane.cursor,
        Some(4),
        "a hidden cursor takes the first row standing"
    );
    assert!(pane.marks.is_empty(), "marks the answer hides drop out");
    assert_eq!(filter.ahead_settled(), None, "taken once");
}

#[test]
fn a_query_typed_while_the_answer_is_out_is_asked_ahead_again() {
    let (mut filter, mut pane) = standing();
    let first = filter.ask_ahead(2).unwrap();
    let typed = filter.typed("o", &mut pane).unwrap();
    assert_eq!(typed.listing, 1);
    // The backend answers both against its own numbering, 2.
    filter.receive(answer(&first, 2, &[4]), &mut pane).unwrap();
    assert_eq!(
        filter.ahead_settled(),
        None,
        "an answer to the old query settles nothing"
    );
    assert_eq!(
        filter.receive(answer(&typed, 2, &[4]), &mut pane),
        Err(Refused::Stale)
    );
    let again = filter.ask_ahead(2).expect("the new query is asked ahead");
    assert_eq!(again.query, "no");
    filter.receive(answer(&again, 2, &[7]), &mut pane).unwrap();
    assert_eq!(filter.ahead_settled(), Some(2));
    pane.listing = 2;
    assert_eq!(filter.renumbered(&mut pane), None);
    assert_eq!(filter.shown(2), Some(&[7][..]));
}

#[test]
fn a_refused_or_broken_answer_ahead_lets_the_numbering_commit_and_ask_again() {
    let (mut filter, mut pane) = standing();
    let asked = filter.ask_ahead(2).unwrap();
    assert_eq!(
        filter.receive(answer(&asked, 3, &[4]), &mut pane),
        Err(Refused::Stale)
    );
    assert_eq!(
        filter.ahead_settled(),
        Some(2),
        "a refusal settles the barrier"
    );
    pane.listing = 2;
    let again = filter
        .renumbered(&mut pane)
        .expect("the committed numbering asks again");
    assert_eq!((again.listing, again.query.as_str()), (2, "n"));
    let (mut filter, _) = standing();
    filter.ask_ahead(2).unwrap();
    filter.refuse_ahead();
    assert_eq!(
        filter.ahead_settled(),
        Some(2),
        "a broken line settles it too"
    );
    assert_eq!(
        filter.asked(),
        None,
        "the broken request is no longer awaited"
    );
}

#[test]
fn closing_drops_the_request_ahead() {
    let (mut filter, mut pane) = standing();
    filter.ask_ahead(2).unwrap();
    filter.close(&mut pane);
    assert_eq!(filter.ahead_settled(), None);
    assert_eq!(filter.ask_ahead(2), None, "nothing stands to ask");
    pane.listing = 2;
    assert_eq!(filter.renumbered(&mut pane), None);
    assert_eq!(filter.shown(2), None);
}
