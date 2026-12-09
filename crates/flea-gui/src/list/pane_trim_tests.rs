use super::*;
use crate::heap_trim::calls;
use gpui::TestAppContext;

fn listed(cx: &TestAppContext, total: usize) -> Pane {
    let mut pane = Pane::new("/old".into(), 620.);
    land(&mut pane, "/old", total, 1);
    pane.use_executor(cx.executor());
    pane
}

fn land(pane: &mut Pane, path: &str, total: usize, listing: usize) {
    let count = total.min(pane.first_count());
    assert!(!pane
        .receive_at(
            Reply::Listed {
                path: path.into(),
                total,
            },
            1,
        )
        .unwrap());
    assert!(pane
        .receive_at(
            Reply::Rows {
                start: 0,
                rows: vec![RowFacts::default(); count],
                listing,
            },
            1,
        )
        .unwrap());
    assert_eq!(pane.held.listing, listing);
}

#[gpui::test]
fn trims_at_commit_when_leaving_a_large_held_folder(cx: &mut TestAppContext) {
    for total in [TRIM_MIN_ROWS - 1, TRIM_MIN_ROWS, 100_000] {
        let mut pane = listed(cx, total);
        let before = calls();
        assert!(pane.begin("/next".into(), Options::default(), 1));
        assert!(pane.swap.holding);
        cx.run_until_parked();
        assert_eq!(calls(), before);

        // A waiting place may already name the destination while the old rows are held.
        pane.show_waiting();
        land(&mut pane, "/next", 0, 2);
        assert_eq!(calls(), before);
        cx.run_until_parked();
        assert_eq!(calls() - before, usize::from(total >= TRIM_MIN_ROWS));
    }
}

#[gpui::test]
fn trims_at_clear_when_leaving_without_a_hold(cx: &mut TestAppContext) {
    let mut pane = listed(cx, TRIM_MIN_ROWS);
    let before = calls();
    let options = Options {
        clear_at_once: true,
        ..Options::default()
    };
    assert!(pane.begin("/next".into(), options, 1));
    assert_eq!(pane.held.total, 0);
    assert_eq!(calls(), before);
    cx.run_until_parked();
    assert_eq!(calls(), before + 1);

    land(&mut pane, "/next", 0, 2);
    cx.run_until_parked();
    assert_eq!(calls(), before + 1);
}

#[gpui::test]
fn trims_when_backend_failure_clears_the_listing(cx: &mut TestAppContext) {
    let mut pane = listed(cx, TRIM_MIN_ROWS);
    let before = calls();
    assert!(pane.fail("backend", "", "", 0, 1));
    assert_eq!(pane.held.total, 0);
    assert_eq!(calls(), before);
    cx.run_until_parked();
    assert_eq!(calls(), before + 1);
}

#[gpui::test]
fn same_folder_relists_do_not_trim(cx: &mut TestAppContext) {
    for options in [
        Options {
            in_place: true,
            ..Options::default()
        },
        Options {
            search: true,
            clear_at_once: true,
            ..Options::default()
        },
    ] {
        let mut pane = listed(cx, TRIM_MIN_ROWS);
        let before = calls();
        assert!(pane.begin("/old".into(), options, 1));
        cx.run_until_parked();
        assert_eq!(calls(), before);

        land(&mut pane, "/old", TRIM_MIN_ROWS, 2);
        cx.run_until_parked();
        assert_eq!(calls(), before);
    }
}

#[gpui::test]
fn sort_renumber_does_not_trim(cx: &mut TestAppContext) {
    let mut pane = listed(cx, TRIM_MIN_ROWS);
    let before = calls();
    pane.swap.sorts_out.push_back(pane.first_count());
    land(&mut pane, "/old", TRIM_MIN_ROWS, 2);
    cx.run_until_parked();
    assert_eq!(calls(), before);
}

#[gpui::test]
fn waits_to_trim_until_a_held_snapshot_drops(cx: &mut TestAppContext) {
    let mut pane = listed(cx, TRIM_MIN_ROWS);
    let drawn = Rc::clone(&pane.held);
    let before = calls();
    assert!(pane.begin("/next".into(), Options::default(), 1));
    land(&mut pane, "/next", 0, 2);
    cx.run_until_parked();
    assert_eq!(calls(), before);

    drop(drawn);
    assert_eq!(calls(), before);
    cx.run_until_parked();
    assert_eq!(calls(), before + 1);
}
