use super::*;
use crate::window::columns_tests::host;

const ROOT: &str = "/rows";
const FIRST_FOLDER: &str = "/rows/d01";

fn pane(shell: &Shell) -> &crate::window::pane::PaneHost {
    shell.panes[0].as_ref().expect("columns pane")
}

fn active_target(shell: &Shell) -> TrackTarget {
    let pane = pane(shell);
    let held = &pane.pane.held;
    TrackTarget {
        slot: Slot::Active,
        path: ROOT.into(),
        position: 0,
        index: 0,
        row: TargetRow::Listing(ListingRow::new(
            held.listing,
            0,
            0,
            held.row(0).expect("active folder"),
        )),
    }
}

fn assert_refused(
    shell: &mut Shell,
    target: &TrackTarget,
    window: &mut Window,
    cx: &mut Context<Shell>,
    reason: &str,
) {
    let before = pane(shell).nav.counters.lists;
    shell.columns_a11y_open(0, target, window, cx);
    assert_eq!(pane(shell).pane.place(), ROOT, "{reason}");
    assert_eq!(pane(shell).nav.counters.lists, before, "{reason}");
}

#[test]
fn columns_accessibility_refuses_stale_active_frame_and_disallowed_input() {
    let mut cx = host::context();
    let (handle, _requests) = host::open(&mut cx, ROOT);
    host::change(&mut cx, handle, host::settle);
    host::frame(&mut cx, handle);
    host::change(&mut cx, handle, |shell, window, cx| {
        let target = active_target(shell);
        let painter = pane(shell)
            .columns
            .as_ref()
            .unwrap()
            .painters
            .get(Slot::Active)
            .expect("active painter")
            .clone();
        {
            let paint = painter.borrow();
            let drawn = paint.drawn.as_ref().expect("active frame");
            assert!(drawn.view().enabled);
            assert_eq!(drawn.row_at(0), Some(0));
            assert!(paint.prepared(0).is_some());
        }

        assert!(shell
            .accessible_viewport_host(0, View::Columns, cx)
            .is_some());
        shell.focus_side = 1;
        assert!(!shell.input_blocked(cx));
        assert_refused(shell, &target, window, cx, "focus moved to the other side");
        shell.focus_side = 0;
        shell.input.blocked = true;
        assert_refused(shell, &target, window, cx, "input blocked");
        shell.input.blocked = false;

        let held = &mut shell.panes[0].as_mut().unwrap().pane.held;
        let stale = Rc::new(crate::list::pane::Held {
            listing: held.listing + 1,
            total: held.total,
            start: held.start,
            rows: held.rows.clone(),
        });
        let original = std::mem::replace(held, stale);
        assert_refused(shell, &target, window, cx, "listing was replaced");
        shell.panes[0].as_mut().unwrap().pane.held = original;

        let shown = painter
            .borrow_mut()
            .drawn
            .as_mut()
            .unwrap()
            .shown
            .replace(Rc::from([1, 0]));
        assert_refused(shell, &target, window, cx, "row moved to a new position");
        painter.borrow_mut().drawn.as_mut().unwrap().shown = shown;

        let tracks = {
            let mut paint = painter.borrow_mut();
            let drawn = paint.drawn.as_mut().unwrap();
            let replaced = Rc::from(drawn.tracks.as_ref());
            std::mem::replace(&mut drawn.tracks, replaced)
        };
        assert_refused(
            shell,
            &target,
            window,
            cx,
            "paint has a stale track snapshot",
        );
        painter.borrow_mut().drawn.as_mut().unwrap().tracks = tracks;

        shell.columns_a11y_open(0, &target, window, cx);
        assert_eq!(pane(shell).pane.place(), FIRST_FOLDER);
    });
}

#[test]
fn columns_accessibility_refuses_a_saved_peek_click_after_rows_change() {
    let mut cx = host::context();
    let (handle, _requests) = host::open(&mut cx, ROOT);
    host::change(&mut cx, handle, |shell, window, cx| {
        host::peek(shell, FIRST_FOLDER, &[("before", true)], false, window, cx);
        host::settle(shell, window, cx);
    });
    host::frame(&mut cx, handle);
    host::change(&mut cx, handle, |shell, window, cx| {
        shell.columns_event(
            0,
            &crate::backend::Event::Changed {
                path: FIRST_FOLDER.into(),
            },
            window,
            cx,
        );
        host::peek(shell, FIRST_FOLDER, &[("after", true)], false, window, cx);
    });
    host::frame(&mut cx, handle);
    host::change(&mut cx, handle, |shell, window, cx| {
        let mut saved = TrackTarget {
            slot: Slot::Child,
            path: FIRST_FOLDER.into(),
            position: 0,
            index: 0,
            row: TargetRow::Peek {
                name: "before".into(),
                dir: true,
            },
        };
        assert_refused(shell, &saved, window, cx, "peek identity changed");
        saved.row = TargetRow::Peek {
            name: "after".into(),
            dir: true,
        };
        shell.columns_a11y_open(0, &saved, window, cx);
        assert_eq!(pane(shell).pane.place(), "/rows/d01/after");
    });
}

#[gpui::test]
fn columns_accessibility_exposes_localized_emblem_descriptions(cx: &mut gpui::TestAppContext) {
    use crate::window::dispatch::test_shell::{land, open_root_with};
    use flea::protocol::RowFacts;
    use flea::ui_logic_plugin_settings::emblems::Emblem;
    use gpui::accesskit::Role as AkRole;

    let (shell, mut cx) = open_root_with(cx, r#""view":"columns","keys":"default""#, None);
    land(
        &shell,
        &mut cx,
        "/files",
        vec![
            RowFacts {
                name: "plain.txt".into(),
                ..RowFacts::default()
            },
            RowFacts {
                name: "synced.txt".into(),
                emblems: [Some(Emblem::Synced), None],
                ..RowFacts::default()
            },
            RowFacts {
                name: "pair.txt".into(),
                emblems: [Some(Emblem::Syncing), Some(Emblem::Shared)],
                ..RowFacts::default()
            },
        ],
        1,
    );
    cx.simulate_accessibility_activation();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
        let update = window.last_a11y_update().expect("columns a11y update");
        let desc = |label: &str| {
            update
                .tree
                .nodes
                .iter()
                .find(|(_, node)| node.role() == AkRole::ListItem && node.label() == Some(label))
                .unwrap_or_else(|| panic!("missing columns ListItem {label:?}"))
                .1
                .description()
                .map(str::to_owned)
        };
        assert_eq!(desc("plain.txt"), None);
        assert_eq!(desc("synced.txt").as_deref(), Some("Synced"));
        assert_eq!(desc("pair.txt").as_deref(), Some("Syncing, Shared"));
    });
}
