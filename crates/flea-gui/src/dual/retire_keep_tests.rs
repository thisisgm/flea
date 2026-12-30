//! What a fresh right pane could not give back keeps the old one past its grace: a merge only its backend undoes, and found rows.
use super::{
    retire::GRACE,
    retire_tests::{dual, kept, list, pass, view},
};
use crate::{
    backend::{Backend, Closing, Event},
    g2::{
        file_search::{Host, Search, StripKey},
        listing_filter::filter::{Filter, PaneSeam},
    },
    state::Shell,
    window::{navigate::Step, pane::PaneHost, startup::View},
};
use flea::{
    protocol::{Reply, RowFacts},
    ui_logic_rail_places::recent::Visit,
};
use gpui::{Context, Entity, VisualTestContext, Window};

fn edit<R>(
    shell: &Entity<Shell>,
    window: &mut VisualTestContext,
    act: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) -> R,
) -> R {
    let done = window.update(|window, cx| shell.update(cx, |shell, cx| act(shell, window, cx)));
    window.run_until_parked();
    done
}

fn waits(shell: &Entity<Shell>, window: &mut VisualTestContext) -> bool {
    window.read(|cx| shell.read(cx).dual_focus.retire.waits_without_a_timer())
}

/// The backend's own line, recorded and then handed to the window as the reader hands it.
fn answer(shell: &Entity<Shell>, window: &mut VisualTestContext, line: &str) {
    edit(shell, window, |shell, window, cx| {
        let host = shell.panes[1].as_ref().unwrap();
        host.backend.as_ref().unwrap().test_answered(line);
        shell.receive(1, Backend::test_wire_line(line), window, cx);
        cx.notify();
    });
}

fn found() -> Vec<RowFacts> {
    ["a.txt", "b.txt", "c.txt"]
        .map(|name| RowFacts {
            name: name.into(),
            ..Default::default()
        })
        .into()
}

/// The cursor and a mark on found rows, set as a user leaves them.
fn mark(host: &mut PaneHost) {
    host.pane.cursor = 2;
    *host.selected = vec![1, 2];
}

/// Leaving Dual past the grace keeps the found rows, their cursor and their marks, and Dual shows them again.
fn assert_stands(shell: &Entity<Shell>, window: &mut VisualTestContext) {
    let stands = |window: &mut VisualTestContext| {
        window.read(|cx| {
            let host = shell.read(cx).panes[1].as_ref().expect("the pane stays");
            assert_eq!(host.pane.held.total, 3);
            assert_eq!(host.pane.held.row(2).unwrap().name, "c.txt");
            assert_eq!(host.pane.cursor, 2);
            assert_eq!(*host.selected, [1, 2]);
        })
    };
    stands(window);
    view(shell, View::List, window);
    pass(GRACE * 10, window);
    stands(window);
    assert!(waits(shell, window), "waiting costs no wakeups");
    view(shell, View::Dual, window);
    stands(window);
}

/// An ordinary folder on the right is let go again.
fn assert_retires(
    shell: &Entity<Shell>,
    closing: &dyn Fn() -> Closing,
    window: &mut VisualTestContext,
) {
    view(shell, View::List, window);
    pass(GRACE, window);
    assert!(!kept(shell, window), "an ordinary folder is let go");
    assert!(matches!(closing(), Closing::Quit(_)));
}

#[gpui::test]
fn a_merge_made_on_the_right_can_be_undone_after_dual_comes_back(cx: &mut gpui::TestAppContext) {
    let (shell, _, mut window) = dual(cx);
    let (right, mut sent) = Backend::test_lines();
    let closing = right.closing_probe();
    edit(&shell, &mut window, |shell, _, _| {
        shell.panes[1].as_mut().unwrap().backend = Some(right);
        let backend = shell.panes[1].as_ref().unwrap().backend.as_ref().unwrap();
        let merge = r#"{"c":"transfer","op":"copy","paths":["/left/trip"],"dest":"/right","collide":"merge","collideId":1,"inner":"keep"}"#;
        backend.line(merge.into()).unwrap();
    });
    answer(
        &shell,
        &mut window,
        r#"{"t":"transferstarted","id":12,"n":1,"moving":false}"#,
    );
    answer(
        &shell,
        &mut window,
        r#"{"t":"transferdone","id":12,"ok":1,"failed":0,"skipped":0,"cancelled":false,"retryPaths":[],"durable":false,"note":"","merged":2,"keptBoth":0,"into":"trip"}"#,
    );
    view(&shell, View::List, &mut window);
    pass(GRACE * 10, &mut window);
    assert!(
        kept(&shell, &mut window),
        "only this backend can undo its merge"
    );
    assert_eq!(closing(), Closing::Open);

    view(&shell, View::Dual, &mut window);
    while sent().is_some() {}
    edit(&shell, &mut window, |shell, _, cx| {
        shell.focus_pane(1, cx);
        assert!(shell.operation_action("undo", cx));
    });
    let lines: Vec<String> = std::iter::from_fn(&mut sent).collect();
    assert!(
        lines.iter().any(|line| line == r#"{"c":"undo"}"#),
        "the backend that merged is asked: {lines:?}"
    );
    answer(
        &shell,
        &mut window,
        r#"{"t":"undone","op":"merge","ok":true}"#,
    );
    assert_retires(&shell, &closing, &mut window);
}

#[gpui::test]
fn a_merge_undone_while_the_pane_is_hidden_lets_it_go(cx: &mut gpui::TestAppContext) {
    let (shell, closing, mut window) = dual(cx);
    let merged = r#"{"t":"transferdone","id":12,"ok":1,"failed":0,"skipped":0,"cancelled":false,"merged":2,"keptBoth":0,"into":"trip"}"#;
    answer(&shell, &mut window, merged);
    view(&shell, View::List, &mut window);
    pass(GRACE * 10, &mut window);
    assert!(kept(&shell, &mut window) && waits(&shell, &mut window));
    answer(
        &shell,
        &mut window,
        r#"{"t":"undone","op":"merge","ok":true}"#,
    );
    pass(GRACE, &mut window);
    assert!(!kept(&shell, &mut window));
    assert!(matches!(closing(), Closing::Quit(_)));
}

fn search_key(shell: &mut Shell, key: StripKey, window: &mut Window, cx: &mut Context<Shell>) {
    let press = |search: &mut Search, host: &mut dyn Host| {
        search.key(key, host);
    };
    shell.search_update(1, None, press, window, cx);
}

#[gpui::test]
fn search_results_on_the_right_outlive_dual_until_search_is_left(cx: &mut gpui::TestAppContext) {
    let (shell, closing, mut window) = dual(cx);
    edit(&shell, &mut window, |shell, window, cx| {
        shell.focus_pane(1, cx);
        assert!(shell.search_action("search", window, cx));
        search_key(shell, StripKey::Text("t".into()), window, cx);
        let generation = shell.panes[1].as_ref().unwrap().search.owner.session.r#gen as usize;
        for reply in [
            Reply::Listed {
                path: "/right".into(),
                total: 3,
            },
            Reply::Rows {
                start: 0,
                rows: found(),
                listing: 3,
            },
        ] {
            shell.receive(1, Event::Session { generation, reply }, window, cx);
        }
        let settled = format!(
            r#"{{"t":"searched","n":3,"scanned":9,"ms":1,"cancelled":false,"gen":{generation},"walking":false}}"#
        );
        shell.receive(1, Backend::test_reply_line(&settled), window, cx);
        let host = shell.panes[1].as_mut().unwrap();
        assert!(host.pane.state.search, "the pane shows results");
        mark(host);
    });
    assert_stands(&shell, &mut window);

    edit(&shell, &mut window, |shell, window, cx| {
        search_key(shell, StripKey::Escape, window, cx);
        list(shell, 4, window, cx);
    });
    window.read(|cx| {
        let host = shell.read(cx).panes[1].as_ref().unwrap();
        assert!(!host.pane.state.search && !host.search.owner.active());
        assert_eq!(host.pane.held.total, 200, "the folder is back");
    });
    assert_retires(&shell, &closing, &mut window);
}

#[gpui::test]
fn recent_on_the_right_outlives_dual_until_it_is_closed(cx: &mut gpui::TestAppContext) {
    let (shell, closing, mut window) = dual(cx);
    edit(&shell, &mut window, |shell, window, cx| {
        let visit = |name: &str| Visit {
            path: format!("/{name}"),
            stamp: "2026-12-13T00:00:00Z".into(),
        };
        let visits = ["a.txt", "b.txt", "c.txt"].map(visit).into();
        shell.recent_open(1, visits, window, cx);
        for reply in [
            Reply::Listed {
                path: "/".into(),
                total: 3,
            },
            Reply::Rows {
                start: 0,
                rows: found(),
                listing: 3,
            },
        ] {
            let event = Event::test_answer(reply, &shell.panes[1].as_ref().unwrap().pane);
            shell.receive(1, event, window, cx);
        }
        let host = shell.panes[1].as_mut().unwrap();
        assert!(host.recent.on);
        mark(host);
    });
    assert_stands(&shell, &mut window);

    edit(&shell, &mut window, |shell, window, cx| {
        assert_eq!(shell.step(1, Step::Back, window, cx), Ok(true));
        list(shell, 4, window, cx);
        let host = shell.panes[1].as_ref().unwrap();
        assert!(!host.recent.on);
        assert_eq!(host.pane.path(), "/right");
    });
    assert_retires(&shell, &closing, &mut window);
}

#[gpui::test]
fn a_filter_on_the_right_outlives_dual_until_it_is_cleared(cx: &mut gpui::TestAppContext) {
    let (shell, closing, mut window) = dual(cx);
    edit(&shell, &mut window, |shell, _, cx| {
        let narrow = |filter: &mut Filter, pane: &mut dyn PaneSeam| {
            filter.start();
            filter.typed("row-1", pane)
        };
        shell.filter_update(1, narrow, cx);
    });
    view(&shell, View::List, &mut window);
    pass(GRACE * 10, &mut window);
    assert!(kept(&shell, &mut window) && waits(&shell, &mut window));
    window.read(|cx| {
        let host = shell.read(cx).panes[1].as_ref().unwrap();
        assert_eq!(host.filter.owner.query(), "row-1");
    });
    view(&shell, View::Dual, &mut window);
    edit(&shell, &mut window, |shell, _, cx| {
        let clear = |filter: &mut Filter, pane: &mut dyn PaneSeam| {
            filter.close(pane);
            None
        };
        shell.filter_update(1, clear, cx);
    });
    assert_retires(&shell, &closing, &mut window);
}

#[gpui::test]
fn a_merge_that_failed_before_copying_still_retires(cx: &mut gpui::TestAppContext) {
    let (shell, closing, mut window) = dual(cx);
    let failed = r#"{"t":"transferdone","id":12,"ok":0,"failed":1,"skipped":0,"cancelled":false,"retryPaths":[],"durable":false,"note":"","merged":0,"keptBoth":0,"into":"trip"}"#;
    answer(&shell, &mut window, failed);
    edit(&shell, &mut window, |shell, _, cx| {
        if let Some(view) = shell.operation_view(1) {
            view.update(cx, |overlay, cx| {
                overlay.model.jobs.rows.clear();
                cx.notify();
            });
        }
    });
    assert_retires(&shell, &closing, &mut window);
}

#[gpui::test]
fn retirement_after_a_finished_operation_reports_no_backend_stopped_error(
    cx: &mut gpui::TestAppContext,
) {
    let (shell, closing, mut window) = dual(cx);
    let errors = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let seen = errors.clone();
    let _watch = window.update(|_, cx| {
        cx.subscribe(
            &shell,
            move |_, update: &crate::g2::file_ops::join::OperationUpdate, _| {
                for line in &update.said {
                    if line.error {
                        seen.borrow_mut().push(line.text.clone());
                    }
                }
            },
        )
    });
    edit(&shell, &mut window, |shell, window, cx| {
        let _ = shell.operation_overlay(1, window, cx);
    });
    assert_retires(&shell, &closing, &mut window);
    assert!(
        errors.borrow().is_empty(),
        "retiring an idle operations view must not report a backend-stopped error: {:?}",
        errors.borrow()
    );
    window.read(|cx| assert!(shell.read(cx).operation_view(1).is_none()));
}

#[gpui::test]
fn an_in_flight_flash_closed_before_started_outlives_dual_until_done(
    cx: &mut gpui::TestAppContext,
) {
    let (shell, _, mut window) = dual(cx);
    let (right, mut sent) = Backend::test_lines();
    let closing = right.closing_probe();
    edit(&shell, &mut window, |shell, window, cx| {
        shell.panes[1].as_mut().unwrap().backend = Some(right);
        shell.operations.archive.flash_side = 1;
        let effects = shell
            .operations
            .archive
            .flash
            .open_with_image("/files/chosen.iso");
        shell.archive_effects(1, effects, window, cx);
    });
    answer(
        &shell,
        &mut window,
        r#"{"t":"flashimage","path":"/files/chosen.iso","kind":"iso","bytes":100,"unpacked":100,"known":true,"member":""}"#,
    );
    answer(
        &shell,
        &mut window,
        r#"{"t":"flashtargets","drives":[{"dev":"sdz","seq":3,"serial":"S1","label":"STICK","model":"Fixture","bytes":4096,"volumes":[],"refused":""}]}"#,
    );
    while sent().is_some() {}
    edit(&shell, &mut window, |shell, window, cx| {
        let press = shell.operations.archive.flash.press_flash();
        shell.archive_effects(1, press, window, cx);
        let hide = shell.operations.archive.flash.close();
        shell.archive_effects(1, hide, window, cx);
        let flash = &shell.operations.archive.flash;
        assert!(!flash.shown() && !flash.running() && flash.pending());
    });
    let lines: Vec<String> = std::iter::from_fn(&mut sent).collect();
    assert!(
        lines.iter().any(|line| line.contains(r#""c":"flash""#)),
        "flash request reached the right backend: {lines:?}"
    );
    view(&shell, View::List, &mut window);
    pass(GRACE * 10, &mut window);
    assert!(kept(&shell, &mut window) && waits(&shell, &mut window));
    assert_eq!(closing(), Closing::Open);

    answer(
        &shell,
        &mut window,
        r#"{"t":"flashdone","id":1,"ok":true,"phase":"verify","at":0,"err":"","blank":false}"#,
    );
    pass(GRACE, &mut window);
    assert!(!kept(&shell, &mut window));
    assert!(matches!(closing(), Closing::Quit(_)));
}
