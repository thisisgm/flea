//! Shared rail shortcuts take the same user bindings as the listing.
use super::*;
use flea::keys::user::{parse, Verdict};

fn rail_mode(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Mode {
    shell.read_with(cx, |shell, cx| {
        shell.rail.as_ref().unwrap().host.read(cx).rail.mode()
    })
}

#[gpui::test]
fn rail_user_keys_apply_in_listing_and_rail_focus(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_global(crate::state::constructor_fixture::NoSettingsWorker));
    for focused in [false, true] {
        let (shell, mut cx) = open(false, "list", cx);
        let path = shell.read_with(&cx, |shell, _| {
            shell.panes[0].as_ref().unwrap().path.clone()
        });
        crate::window::dispatch::test_shell::land(&shell, &mut cx, &path, Vec::new(), 1);
        shell.update_in(&mut cx, |shell, window, cx| {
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
[[ctrl]]
key = "G"
action = "sidebar"
replaces = "searchContents"
"#,
            );
            shell.user_keys_changed(window, cx);
            assert_eq!(
                shell.user_keys.facts.current_verdicts("default").unwrap(),
                &[
                    Verdict::Live,
                    Verdict::Replaces("sidebar"),
                    Verdict::Replaces("addNetwork"),
                    Verdict::Replaces("searchContents"),
                ]
            );
        });

        let shown = |cx: &mut VisualTestContext| rail_mode(&shell, cx) != Mode::Hidden;
        if focused {
            tab_to_rail(&shell, &mut cx);
        }
        assert!(shown(&mut cx));
        cx.simulate_keystrokes("alt-1");
        frame(&mut cx);
        assert!(
            !shown(&mut cx),
            "Alt+1 must hide the sidebar, rail focus={focused}"
        );
        cx.simulate_keystrokes("alt-1");
        frame(&mut cx);
        assert!(shown(&mut cx));

        if focused {
            tab_to_rail(&shell, &mut cx);
        }
        cx.simulate_keystrokes("ctrl-g");
        frame(&mut cx);
        assert!(
            !shown(&mut cx),
            "Ctrl+G must replace Search Contents, rail focus={focused}"
        );
        cx.simulate_keystrokes("alt-1");
        frame(&mut cx);
        assert!(shown(&mut cx));

        if focused {
            tab_to_rail(&shell, &mut cx);
        }
        cx.simulate_keystrokes("a");
        frame(&mut cx);
        assert!(
            !shown(&mut cx),
            "a must replace Add Network, rail focus={focused}"
        );
        cx.simulate_keystrokes("alt-1");
        frame(&mut cx);
        assert!(shown(&mut cx));

        if focused {
            tab_to_rail(&shell, &mut cx);
        }
        cx.simulate_keystrokes("ctrl-b");
        frame(&mut cx);
        assert!(shown(&mut cx), "Ctrl+B must leave sidebar visibility alone");
        assert!(
            shell.read_with(&cx, |shell, _| shell.view == View::Grid),
            "Ctrl+B must switch to Grid, rail focus={focused}"
        );
        shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
    }
}

#[gpui::test]
fn rail_user_keys_sidebar_replacement_only_cuts_with_listing_focus(cx: &mut TestAppContext) {
    use crate::window::dispatch::test_shell::{land, open_root, row, sent};

    cx.update(|cx| cx.set_global(crate::state::constructor_fixture::NoSettingsWorker));
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", vec![row("row-0", false)], 1);
    shell.update_in(&mut cx, |shell, window, cx| {
        let host = shell.panes[0].as_mut().unwrap();
        assert!(!host.pane.busy());
        *host.selected = vec![0];
        crate::window::user_keys::test_fixture::seed(shell, cx);
        shell.user_keys.facts.keys =
            parse("[[ctrl]]\nkey = \"B\"\naction = \"cut\"\nreplaces = \"sidebar\"\n");
        shell.user_keys_changed(window, cx);
        assert_eq!(
            shell.user_keys.facts.current_verdicts("default").unwrap(),
            &[Verdict::Replaces("sidebar")]
        );
    });

    tab_to_rail(&shell, &mut cx);
    let mode = rail_mode(&shell, &mut cx);
    let _ = sent();
    cx.simulate_keystrokes("ctrl-b");
    frame(&mut cx);
    let requests = sent();
    assert!(
        !requests.iter().any(|line| matches!(
            flea::json::field_str(line, "c").as_deref(),
            Some("paths" | "clipSet")
        )),
        "the rail must swallow the Cut replacement: {requests:?}"
    );
    assert_eq!(rail_mode(&shell, &mut cx), mode);

    cx.simulate_keystrokes("escape");
    frame(&mut cx);
    cx.update(|window, cx| {
        shell.read_with(cx, |shell, _| {
            assert!(shell.focus.is_focused(window));
            assert_eq!(shell.keyboard.context, flea::keys::Context::Listing);
        })
    });
    let _ = sent();
    cx.simulate_keystrokes("ctrl-b");
    frame(&mut cx);
    let requests = sent();
    assert!(
        requests
            .iter()
            .any(|line| line == r#"{"c":"paths","rows":[0]}"#),
        "listing Cut must resolve the selected row: {requests:?}"
    );
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.receive(
            0,
            crate::backend::Event::Paths(vec!["/files/row-0".into()]),
            window,
            cx,
        );
    });
    let requests = sent();
    assert!(
        requests.iter().any(|line| {
            line.contains(r#""c":"clipSet","op":"cut""#) && line.contains("/files/row-0")
        }),
        "listing Cut must publish the selected file: {requests:?}"
    );
    assert_eq!(rail_mode(&shell, &mut cx), mode);
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
