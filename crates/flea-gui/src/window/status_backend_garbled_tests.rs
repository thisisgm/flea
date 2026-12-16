use super::*;
use crate::{
    backend::Event,
    navigation::history::{Entry, Stack},
    pane::swap::Options,
    window::{navigate::Step, startup::LISTING_WAIT_MS},
};
use flea::protocol::{Reply, RowFacts};
use gpui::{Context, Window};

pub(super) fn advance(cx: &mut TestAppContext, ms: u64) {
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(ms));
    cx.run_until_parked();
}

pub(super) fn pair(
    shell: &mut Shell,
    path: &str,
    total: usize,
    count: usize,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.receive(
        0,
        Event::Reply(Reply::Listed {
            path: path.into(),
            total,
        }),
        window,
        cx,
    );
    shell.receive(
        0,
        Event::Reply(Reply::Rows {
            start: 0,
            rows: vec![RowFacts::default(); count],
            listing: 3,
        }),
        window,
        cx,
    );
}

#[gpui::test]
fn atomicity_late_garble_gives_a_slow_listing_its_full_grace(cx: &mut TestAppContext) {
    let (backend, _requests) = Backend::test_channel();
    let handle = cx.add_window(|_, cx| crate::state::tests::shell_with(backend, cx));
    frame(cx, handle);
    handle
        .update(cx, |shell, window, cx| {
            assert_eq!(
                shell.step(0, Step::Open("/next".into()), window, cx),
                Ok(true)
            );
        })
        .unwrap();
    advance(cx, 9_950);
    handle
        .update(cx, |shell, window, cx| {
            shell.receive(0, Backend::test_wire_line("garbled"), window, cx);
        })
        .unwrap();
    advance(cx, 51);
    handle
        .update(cx, |shell, _, _| {
            let host = shell.panes[0].as_ref().unwrap();
            assert!(host.waiting);
            assert_eq!(host.pane.state.kind, crate::pane::Kind::Waiting);
            assert!(host.pane.busy());
            assert!(!shell.surfaces[0].garbled_swap());
        })
        .unwrap();
    advance(cx, 1_999);
    handle
        .update(cx, |shell, window, cx| {
            pair(shell, "/next", 1, 1, window, cx);
            assert!(shell.panes[0].as_ref().unwrap().garbled_wait.is_none());
        })
        .unwrap();
    advance(cx, LISTING_WAIT_MS);
    frame(cx, handle);
    handle
        .update(cx, |shell, _, _| {
            let pane = shell.pane(0).unwrap();
            assert!(!pane.busy());
            assert_eq!((pane.path(), pane.held.total), ("/next", 1));
            assert!(!shell.surfaces[0].garbled_swap());
        })
        .unwrap();
}

#[gpui::test]
fn atomicity_garbled_retained_refresh_recovers_without_a_prearmed_deadline(
    cx: &mut TestAppContext,
) {
    let (backend, _requests) = Backend::test_channel();
    let handle = cx.add_window(|_, cx| crate::state::tests::shell_with(backend, cx));
    frame(cx, handle);
    handle
        .update(cx, |shell, window, cx| {
            let pane = &mut shell.panes[0].as_mut().unwrap().pane;
            assert!(pane.begin(
                pane.path().to_owned(),
                Options {
                    in_place: true,
                    ..Options::default()
                },
                pane.now(),
            ));
            assert!(pane.swap.retains_rows());
            assert!(shell.deadlines[0].is_none());
            shell.receive(0, Backend::test_wire_line("garbled"), window, cx);
            assert!(shell.panes[0].as_ref().unwrap().garbled_wait.is_some());
        })
        .unwrap();
    advance(cx, LISTING_WAIT_MS + 1);
    handle
        .update(cx, |shell, _, _| {
            let pane = shell.pane(0).unwrap();
            assert!(!pane.busy());
            assert_eq!(pane.state.kind, crate::pane::Kind::Error);
            assert_eq!(pane.state.target, "/files");
            assert!(shell.surfaces[0].garbled_swap());
        })
        .unwrap();
}

#[gpui::test]
fn atomicity_garbled_lines_preserve_the_parked_cursor_restore(cx: &mut TestAppContext) {
    for garble_before_pair in [true, false] {
        let (backend, mut requests) = Backend::test_lines();
        let handle = cx.add_window(|_, cx| crate::state::tests::shell_with(backend, cx));
        frame(cx, handle);
        handle
            .update(cx, |shell, window, cx| {
                shell.after_navigation(0, "/files", window, cx);
                let host = shell.panes[0].as_mut().unwrap();
                host.nav
                    .history
                    .push(Stack::Back, Entry::new("/next", "restored", 1));
                assert_eq!(shell.step(0, Step::Back, window, cx), Ok(true));
                if garble_before_pair {
                    shell.receive(0, Backend::test_wire_line("garbled"), window, cx);
                }
            })
            .unwrap();
        advance(cx, 100);
        let (count, index) = handle
            .update(cx, |shell, window, cx| {
                let count = shell.pane(0).unwrap().first_count();
                let index = count * 2;
                pair(shell, "/next", index + count, count, window, cx);
                if !garble_before_pair {
                    shell.receive(0, Backend::test_wire_line("garbled"), window, cx);
                }
                let host = shell.panes[0].as_ref().unwrap();
                assert!(host
                    .pane
                    .swap
                    .pending
                    .as_ref()
                    .unwrap()
                    .parked_until
                    .is_some());
                assert!(host.garbled_wait.is_none());
                (count, index)
            })
            .unwrap();
        assert!(std::iter::from_fn(&mut requests)
            .any(|line| line.contains(r#""c":"locate""#) && line.contains("/next/restored")));
        advance(cx, 300);
        handle
            .update(cx, |shell, window, cx| {
                assert!(shell.pane(0).unwrap().swap.has_ready());
                assert!(!shell.surfaces[0].garbled_swap());
                let line = format!(
                    r#"{{"t":"located","directory":"/next","path":"/next/restored","index":{index}}}"#
                );
                shell.receive(0, Backend::test_wire_line(&line), window, cx);
                let request = shell.pane(0).unwrap().requests.outstanding.unwrap();
                let mut rows = vec![RowFacts::default(); request.count.min(index + count - request.start)];
                rows[index - request.start].name = "restored".into();
                shell.receive(
                    0,
                    Event::Reply(Reply::Rows { start: request.start, rows, listing: 3 }),
                    window,
                    cx,
                );
            })
            .unwrap();
        frame(cx, handle);
        handle
            .update(cx, |shell, _, _| {
                let pane = shell.pane(0).unwrap();
                assert!(!pane.busy());
                assert_eq!((pane.path(), pane.cursor), ("/next", index));
            })
            .unwrap();
    }
}

#[gpui::test]
fn atomicity_garbled_request_does_not_fail_a_superseding_listing(cx: &mut TestAppContext) {
    let (backend, _requests) = Backend::test_channel();
    let handle = cx.add_window(|_, cx| crate::state::tests::shell_with(backend, cx));
    frame(cx, handle);
    handle
        .update(cx, |shell, window, cx| {
            assert_eq!(
                shell.step(0, Step::Open("/first".into()), window, cx),
                Ok(true)
            );
            shell.receive(0, Backend::test_wire_line("garbled"), window, cx);
        })
        .unwrap();
    advance(cx, 100);
    handle
        .update(cx, |shell, window, cx| {
            assert!(shell.navigate(
                0,
                "/next".into(),
                None,
                Options {
                    supersede: true,
                    ..Options::default()
                },
                window,
                cx,
            ));
            assert!(shell.panes[0].as_ref().unwrap().garbled_wait.is_none());
        })
        .unwrap();
    advance(cx, LISTING_WAIT_MS + 1);
    handle
        .update(cx, |shell, window, cx| {
            assert!(shell.pane(0).unwrap().busy());
            assert!(!shell.surfaces[0].garbled_swap());
            pair(shell, "/next", 1, 1, window, cx);
        })
        .unwrap();
    frame(cx, handle);
    handle
        .update(cx, |shell, _, _| {
            let pane = shell.pane(0).unwrap();
            assert!(!pane.busy());
            assert_eq!(pane.path(), "/next");
        })
        .unwrap();
}
