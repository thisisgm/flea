//! A standing filter's numbered barrier holds a same-folder listing back until the filter settled its numbering.
use super::*;
use crate::pane::swap::PARKED_WAIT_MS;

fn rows(names: &[&str]) -> Vec<RowFacts> {
    names
        .iter()
        .map(|name| RowFacts {
            name: (*name).into(),
            ..RowFacts::default()
        })
        .collect()
}

/// A settled folder at numbering 1 whose re-read, numbering 2, has just arrived at `at` ms.
fn reread(path: &str, standing: bool, at: u64) -> (Pane, bool) {
    let mut pane = Pane::new("/files".into(), 620.);
    assert!(!pane
        .receive_at(
            Reply::Listed {
                path: "/files".into(),
                total: 3
            },
            0
        )
        .unwrap());
    assert!(pane
        .receive_at(
            Reply::Rows {
                start: 0,
                rows: rows(&["a", "b", "c"]),
                listing: 1
            },
            0
        )
        .unwrap());
    pane.swap.filter.standing = standing;
    let in_place = path == "/files";
    assert!(pane.begin(
        path.into(),
        Options {
            in_place,
            ..Options::default()
        },
        at
    ));
    assert!(!pane
        .receive_at(
            Reply::Listed {
                path: path.into(),
                total: 2
            },
            at
        )
        .unwrap());
    let landed = pane
        .receive_at(
            Reply::Rows {
                start: 0,
                rows: rows(&["a", "c"]),
                listing: 2,
            },
            at,
        )
        .unwrap();
    (pane, landed)
}

#[test]
fn a_standing_filter_holds_the_reread_until_it_settles_that_numbering() {
    let (mut pane, landed) = reread("/files", true, 10);
    assert!(!landed, "the re-read waits for its filter answer");
    assert_eq!(pane.held.listing, 1, "the filtered numbering stays drawn");
    assert_eq!(pane.filter_owed(10), Some(2));
    assert_eq!(
        pane.deadline(10),
        Some(std::time::Duration::from_millis(PARKED_WAIT_MS)),
        "only the barrier's bound is armed while it holds"
    );
    assert!(!pane.tick(11));
    pane.swap.filter.settled = Some(1);
    assert!(
        !pane.tick(12),
        "an answer for another numbering does not settle it"
    );
    pane.swap.filter.settled = Some(2);
    assert_eq!(pane.filter_owed(13), None);
    assert!(pane.tick(13), "the settled numbering commits");
    assert_eq!((pane.held.listing, pane.held.total), (2, 2));
    assert!(!pane.busy());
}

#[test]
fn without_a_standing_filter_the_reread_commits_with_its_rows() {
    let (pane, landed) = reread("/files", false, 10);
    assert!(landed);
    assert_eq!(pane.held.listing, 2);
}

#[test]
fn a_filter_that_never_answers_holds_the_reread_only_until_the_bound() {
    let (mut pane, _) = reread("/files", true, 10);
    assert!(!pane.tick(10 + PARKED_WAIT_MS - 1));
    assert!(
        pane.tick(10 + PARKED_WAIT_MS),
        "the bound lets the listing commit"
    );
    assert_eq!(pane.held.listing, 2);
}

#[test]
fn another_folder_is_never_held_because_its_listing_drops_the_filter() {
    let (pane, landed) = reread("/other", true, 10);
    assert!(landed);
    assert_eq!((pane.path(), pane.held.listing), ("/other", 2));
}

#[test]
fn a_sorts_unheld_pair_waits_behind_the_same_barrier() {
    let (mut pane, _) = reread("/files", false, 0);
    pane.swap.filter.standing = true;
    let count = pane.first_count();
    pane.swap.sorts_out.push_back(count);
    assert!(!pane
        .receive_at(
            Reply::Listed {
                path: "/files".into(),
                total: 2
            },
            10
        )
        .unwrap());
    let landed = pane
        .receive_at(
            Reply::Rows {
                start: 0,
                rows: rows(&["c", "a"]),
                listing: 3,
            },
            10,
        )
        .unwrap();
    assert!(!landed, "the sorted pair waits for its filter answer");
    assert_eq!(pane.held.listing, 2);
    assert_eq!(pane.filter_owed(10), Some(3));
    assert!(!pane.tick(11));
    pane.swap.filter.settled = Some(3);
    assert!(pane.tick(12), "the settled sort lands");
    assert_eq!(pane.held.listing, 3);
    assert_eq!(pane.held.rows[0].name, "c");
    assert!(pane.swap.unheld_ready.is_none());
}

#[test]
fn a_sorts_pair_lands_at_once_without_a_standing_filter() {
    let (mut pane, _) = reread("/files", false, 0);
    let count = pane.first_count();
    pane.swap.sorts_out.push_back(count);
    pane.receive_at(
        Reply::Listed {
            path: "/files".into(),
            total: 2,
        },
        10,
    )
    .unwrap();
    assert!(pane
        .receive_at(
            Reply::Rows {
                start: 0,
                rows: rows(&["c", "a"]),
                listing: 3
            },
            10
        )
        .unwrap());
    assert_eq!(pane.held.listing, 3);
}

#[test]
fn a_window_asked_while_the_sorted_pair_is_held_never_outlives_the_old_numbering() {
    let (mut pane, _) = reread("/files", false, 0);
    pane.swap.filter.standing = true;
    let count = pane.first_count();
    pane.swap.sorts_out.push_back(count);
    pane.receive_at(
        Reply::Listed {
            path: "/files".into(),
            total: 2,
        },
        10,
    )
    .unwrap();
    let landed = pane
        .receive_at(
            Reply::Rows {
                start: 0,
                rows: rows(&["c", "a"]),
                listing: 3,
            },
            10,
        )
        .unwrap();
    assert!(!landed, "the sorted pair waits for its filter answer");
    pane.requests.outstanding = Some(requests::WindowRequest {
        start: 0,
        count,
        listing: 2,
    });
    assert!(
        !pane
            .receive_at(
                Reply::Rows {
                    start: 0,
                    rows: rows(&["c", "a"]),
                    listing: 3,
                },
                11,
            )
            .unwrap(),
        "the backend answers in its new numbering, which the held one refuses"
    );
    assert!(
        pane.requests.outstanding.is_some(),
        "the refused answer leaves the old window asked"
    );
    pane.swap.filter.settled = Some(3);
    assert!(pane.tick(12), "the settled sort lands");
    assert_eq!(
        pane.requests.outstanding, None,
        "a window asked against the old numbering is not left waiting"
    );
}
