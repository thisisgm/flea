use super::*;
use crate::window::{navigate::Step, pane::PaneHost};

#[gpui::test]
fn mounted_transport_accepts_only_current_search_generation(cx: &mut TestAppContext) {
    let (handle, _read) = open(cx);
    key(cx, handle, "f", Some("f"));
    key(cx, handle, "a", Some("a"));
    key(cx, handle, "b", Some("b"));
    answer(cx, handle, 0, 2, Some("Docs/ab.txt"));
    answer(cx, handle, 0, 1, Some("stale.txt"));
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.search.rows_generation.raw(), 2);
        assert_eq!(host.pane.held.rows[0].name, "Docs/ab.txt");
        assert_eq!(host.pane.swap.session.query, "ab");
    });
}

#[gpui::test]
fn mounted_search_replies_do_not_cross_panes(cx: &mut TestAppContext) {
    let (handle, _read) = open(cx);
    edit(cx, handle, |shell, window, cx| {
        let mut right = PaneHost::new("/right".into(), None, 620., &shell.locale);
        right.backend = Some(Backend::test_lines().0);
        shell.panes[1] = Some(right);
        shell.lifecycle.attach(1);
        shell.view = View::Dual;
        shell.focus_side = 0;
        shell.search_action("search", window, cx);
    });
    key(cx, handle, "x", Some("x"));
    reply(
        cx,
        handle,
        1,
        r#"{"t":"searched","n":99,"scanned":99,"ms":1,"cancelled":false,"gen":1,"walking":false}"#,
    );
    edit(cx, handle, |shell, _, _| {
        assert!(
            shell.panes[0]
                .as_ref()
                .unwrap()
                .search
                .owner
                .session
                .running
        );
        assert_eq!(
            shell.panes[0].as_ref().unwrap().search.owner.session.query,
            "x"
        );
        assert!(!shell.panes[1].as_ref().unwrap().search.owner.active());
    });
}

#[gpui::test]
fn mounted_escape_publishes_leaving_and_failure_closes_the_same_owner(cx: &mut TestAppContext) {
    let (handle, _read) = open(cx);
    key(cx, handle, "f", Some("f"));
    key(cx, handle, "x", Some("x"));
    answer(cx, handle, 0, 1, Some("x.txt"));
    key(cx, handle, "escape", None);
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.pane.swap.session.leaving());
        assert!(host
            .pane
            .swap
            .session
            .drops(crate::pane::swap::Generation::from_wire(1)));
        assert!(host.pane.swap.holding);
    });
    edit(cx, handle, |shell, window, cx| {
        shell.receive(
            0,
            BackendEvent::Failed(crate::backend::Failure {
                key: "window.backend_eof",
                detail: String::new(),
            }),
            window,
            cx,
        )
    });
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(!host.search.owner.active());
        assert!(!host.pane.swap.session.open());
    });
}

#[gpui::test]
fn mounted_back_while_walking_arms_one_held_relist(cx: &mut TestAppContext) {
    let (handle, _read) = open(cx);
    key(cx, handle, "f", Some("f"));
    key(cx, handle, "x", Some("x"));
    edit(cx, handle, |shell, window, cx| {
        assert!(
            shell.panes[0]
                .as_ref()
                .unwrap()
                .search
                .owner
                .session
                .running
        );
        assert_eq!(shell.step(0, Step::Back, window, cx), Ok(true));
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.search.owner.relisting());
        assert!(host.pane.swap.session.leaving() && host.pane.swap.holding);
        assert_eq!(host.nav.counters.lists, 1);
    });
}
