//! Shared rail shortcuts take the same user bindings as the listing.
use super::*;
use flea::keys::user::{parse, Verdict};

#[gpui::test]
fn rail_user_keys_apply_in_listing_and_rail_focus(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_global(crate::state::constructor_fixture::NoSettingsWorker));
    for focused in [false, true] {
        let (shell, cx) = open(false, "list", cx);
        let path = shell.read_with(cx, |shell, _| shell.panes[0].as_ref().unwrap().path.clone());
        crate::window::dispatch::test_shell::land(&shell, cx, &path, Vec::new(), 1);
        shell.update_in(cx, |shell, window, cx| {
            assert!(!shell.panes[0].as_ref().unwrap().pane.busy());
            window.focus(&shell.focus, cx);
            crate::window::user_keys::test_fixture::seed(shell, cx);
            shell.user_keys.facts.keys = parse(
                r#"[[alt]]
key = "1"
action = "sidebar"
[[ctrl]]
key = "B"
action = "viewGrid"
replaces = "sidebar"
[[text]]
key = "a"
action = "sidebar"
replaces = "addNetwork"
"#,
            );
            shell.user_keys_changed(window, cx);
            assert_eq!(
                shell.user_keys.facts.current_verdicts("default").unwrap(),
                &[
                    Verdict::Live,
                    Verdict::Replaces("sidebar"),
                    Verdict::Replaces("addNetwork"),
                ]
            );
        });

        let shown = |cx: &mut VisualTestContext| {
            shell.read_with(cx, |shell, cx| {
                shell.rail.as_ref().unwrap().host.read(cx).rail.mode() != Mode::Hidden
            })
        };
        if focused {
            tab_to_rail(&shell, cx);
        }
        assert!(shown(cx));
        cx.simulate_keystrokes("alt-1");
        frame(cx);
        assert!(
            !shown(cx),
            "Alt+1 must hide the sidebar, rail focus={focused}"
        );
        cx.simulate_keystrokes("alt-1");
        frame(cx);
        assert!(shown(cx));

        if focused {
            tab_to_rail(&shell, cx);
        }
        cx.simulate_keystrokes("a");
        frame(cx);
        assert!(
            !shown(cx),
            "a must replace Add Network, rail focus={focused}"
        );
        cx.simulate_keystrokes("alt-1");
        frame(cx);
        assert!(shown(cx));

        if focused {
            tab_to_rail(&shell, cx);
        }
        cx.simulate_keystrokes("ctrl-b");
        frame(cx);
        assert!(shown(cx), "Ctrl+B must leave sidebar visibility alone");
        assert!(
            shell.read_with(cx, |shell, _| shell.view == View::Grid),
            "Ctrl+B must switch to Grid, rail focus={focused}"
        );
        shell.update(cx, |shell, _| shell.stop_for_app_quit());
    }
}
