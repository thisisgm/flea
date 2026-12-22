use super::{
    super::history::{Entry, Stack},
    Landing, Navigator,
};
use crate::pane::{Pane, ROW_HEIGHT};
use flea::protocol::{Reply, RowFacts};

fn entry(path: &str, name: &str, line: f32) -> Entry {
    Entry {
        line: Some(line),
        ..Entry::new(path, name, 0)
    }
}

fn land(nav: &mut Navigator, pane: &mut Pane, path: &str, names: &[&str], listing: usize) {
    let before = pane.path().to_owned();
    let rows = names
        .iter()
        .map(|name| RowFacts {
            name: (*name).into(),
            dir: true,
            ..RowFacts::default()
        })
        .collect::<Vec<_>>();
    let total = rows.len();
    let path = path.into();
    pane.receive(Reply::Listed { path, total }).unwrap();
    let start = 0;
    pane.receive(Reply::Rows {
        start,
        rows,
        listing,
    })
    .unwrap();
    nav.after_reply(pane, &before, &mut Vec::new());
}

#[test]
fn up_reads_the_latest_visit_and_only_for_the_child_it_left() {
    let mut nav = Navigator::default();
    let mut leave = |to: Stack, left: Entry| {
        nav.history.leave(&left.path);
        nav.history.push(to, left);
        let line = |folder: &str, child: &str| nav.history.line_of(folder, child);
        (line("/a", "/a/b"), line("/a/", "/a/b/"), line("/", "/a"))
    };
    leave(Stack::Back, entry("/a", "b", 10.));
    leave(Stack::Back, entry("/a/b", "x", 20.));
    leave(Stack::Back, entry("/a/", "b", 30.));
    assert_eq!(
        leave(Stack::Back, entry("/", "a", 40.)),
        (Some(30.), Some(30.), Some(40.))
    );
    assert_eq!(
        leave(Stack::Forward, entry("/a", "b", 50.)).0,
        Some(50.),
        "Back put the newer visit on Forward"
    );
    assert_eq!(
        leave(Stack::Forward, entry("/a", "c", 60.)).0,
        None,
        "the folder was last left from another row, so the older line is stale"
    );
    nav.history.forward.clear();
    assert_eq!(nav.history.line_of("/a", "/a/b"), None, "and stays stale");
    assert_eq!(nav.history.line_of("/never", "/never/b"), None);
}

#[test]
fn a_return_shows_the_row_whole_and_a_reread_leaves_it_where_it_was() {
    let mut landing = Landing {
        listing: 1,
        cursor: 0,
        offset: 500.,
        whole: true,
    };
    assert_eq!(landing.offset_in(600., 30.), 500.);
    assert_eq!(landing.offset_in(400., 30.), 370.);
    assert_eq!(landing.offset_in(20., 30.), 0.);
    landing.offset = -70.;
    assert_eq!(landing.offset_in(600., 30.), 0.);
    landing.whole = false;
    assert_eq!(landing.offset_in(600., 30.), -70.);
}

#[test]
fn up_owes_its_line_once_and_a_newer_listing_drops_it() {
    let mut nav = Navigator::default();
    let mut pane = Pane::new("/a".into(), 10. * ROW_HEIGHT);
    land(&mut nav, &mut pane, "/a", &["b", "c"], 1);
    nav.line = Some(28.);
    nav.open(&mut pane, "/a/b").unwrap();
    assert_eq!(nav.history.back[0].line, Some(28.));
    land(&mut nav, &mut pane, "/a/b", &["x"], 2);
    assert_eq!(nav.landing, None, "a new folder owes no line");

    nav.parent(&mut pane).unwrap();
    assert_eq!(nav.climb_line("/a/b"), Some(28.));
    assert_eq!(nav.climb_line("/a/c"), None, "the line is this row's");
    nav.open(&mut pane, "/other").unwrap();
    assert!(nav.climb.is_none(), "the newest navigation wins");
    assert_eq!(nav.pending_select, None, "and takes the Up's row with it");
    land(&mut nav, &mut pane, "/other", &["y"], 3);
    assert_eq!(nav.landing, None);

    nav.open(&mut pane, "/a/b").unwrap();
    land(&mut nav, &mut pane, "/a/b", &["x"], 4);
    nav.parent(&mut pane).unwrap();
    land(&mut nav, &mut pane, "/a", &["b", "c"], 5);
    let owed = nav.landing.take().expect("Up owes the line");
    assert_eq!((owed.listing, owed.cursor, owed.offset), (5, 0, 28.));
    assert!(nav.climb.is_none());
    nav.refresh(&mut pane, Some("/a/b".into())).unwrap();
    land(&mut nav, &mut pane, "/a", &["b", "c"], 6);
    assert_eq!(
        nav.landing, None,
        "a refresh of the same row is not a return"
    );
}

// Up past the root asks for the listing already out, which still owes the row the first Up left.
#[test]
fn a_second_up_past_the_root_keeps_the_first_ones_row() {
    let mut nav = Navigator::default();
    let mut pane = Pane::new("/".into(), 10. * ROW_HEIGHT);
    land(&mut nav, &mut pane, "/", &["a", "b"], 1);
    nav.line = Some(28.);
    nav.open(&mut pane, "/a").unwrap();
    land(&mut nav, &mut pane, "/a", &["x"], 2);
    assert_eq!(nav.parent(&mut pane), Ok(true));
    assert_eq!(nav.parent(&mut pane), Ok(false));
    land(&mut nav, &mut pane, "/", &["a", "b"], 3);
    assert_eq!(nav.landing.map(|landing| landing.offset), Some(28.));
}

// The row left the disk, the folder emptied, or its locate failed: each ends the Up with its line.
#[test]
fn an_abandoned_selection_drops_the_ups_line() {
    type End = fn(&mut Navigator, &mut Pane);
    let ends: [(&str, &[&str], End); 3] = [
        ("missed", &["c"], |nav, pane| {
            let (_, id) = nav.select_locate.expect("the row is being located");
            assert!(nav.take_selected(pane, "/a", id, true, &[], &mut Vec::new()));
        }),
        ("empty", &[], |_, _| {}),
        ("refused", &["c"], |nav, pane| {
            nav.after_failure(pane, "locate")
        }),
    ];
    for (why, names, end) in ends {
        let mut nav = Navigator::default();
        let mut pane = Pane::new("/a".into(), 10. * ROW_HEIGHT);
        land(&mut nav, &mut pane, "/a", &["b", "c"], 1);
        nav.line = Some(28.);
        nav.open(&mut pane, "/a/b").unwrap();
        land(&mut nav, &mut pane, "/a/b", &["x"], 2);
        nav.parent(&mut pane).unwrap();
        assert_eq!(nav.climb_line("/a/b"), Some(28.), "{why}");
        land(&mut nav, &mut pane, "/a", names, 3);
        end(&mut nav, &mut pane);
        assert_eq!(nav.pending_select, None, "{why}");
        assert_eq!(nav.select_locate, None, "{why}");
        assert!(nav.climb.is_none(), "{why}");
        assert_eq!(nav.landing, None, "{why}");
    }
}
