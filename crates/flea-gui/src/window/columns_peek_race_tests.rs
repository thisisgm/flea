use super::*;

#[test]
fn a_watch_change_during_initial_and_refresh_peeks_is_replayed_only_while_drawn() {
    const CHILD: &str = "/srv/a/b/c/d01";
    let mut cx = host::context();
    let (handle, _requests) = host::open(&mut cx, "/srv/a/b/c");
    host::change(&mut cx, handle, |shell, window, cx| {
        let ask_count = |shell: &crate::state::Shell| {
            shell.panes[0]
                .as_ref()
                .unwrap()
                .columns
                .as_ref()
                .unwrap()
                .area
                .peek_requests
        };
        let changed = |shell: &mut crate::state::Shell,
                       window: &mut gpui::Window,
                       cx: &mut gpui::Context<_>| {
            shell.receive(0, Event::Changed { path: CHILD.into() }, window, cx);
        };
        let before = ask_count(shell);
        changed(shell, window, cx);
        changed(shell, window, cx);
        assert_eq!(ask_count(shell), before);
        host::peek(shell, CHILD, &[("initial.txt", false)], false, window, cx);
        assert_eq!(
            ask_count(shell),
            before + 1,
            "initial scan owes one refresh"
        );

        changed(shell, window, cx);
        assert_eq!(
            ask_count(shell),
            before + 1,
            "the first refresh is still scanning"
        );
        host::peek(shell, CHILD, &[("new.txt", false)], false, window, cx);
        assert_eq!(
            ask_count(shell),
            before + 2,
            "refresh scan owes one more read"
        );

        changed(shell, window, cx);
        shell.set_view(View::List, window, cx);
        let before = ask_count(shell);
        host::peek(shell, CHILD, &[("after.txt", false)], false, window, cx);
        assert_eq!(ask_count(shell), before, "a departed column owes no read");
    });
}
