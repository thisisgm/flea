//! Pane state changes observed after input and backend replies through the mounted Root.
use super::{
    menus_tests::settle,
    test_shell::{land, land_on, open_root_with, row},
};
use crate::{list::sizes, state::Shell};
use gpui::{Entity, TestAppContext, VisualTestContext};

fn writable_empty(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize, listing: usize) {
    land_on(shell, cx, side, "/files", vec![], 0, listing);
    shell.update(cx, |shell, cx| {
        let host = shell.panes[side].as_mut().unwrap();
        host.backend.as_ref().unwrap().test_writable("/files", true);
        host.sizes = sizes::State::settled_fixture(host.pane.held.clone(), host.path.clone(), "");
        cx.notify();
    });
    settle(cx);
}

/// EY-112: v0.3.12 PaneStates.qml:38 names the bound newFolder chord under the empty hero while key hints are on.
#[gpui::test]
fn pb_pane_empty_folder_hint_follows_the_key_hints_setting(cx: &mut TestAppContext) {
    let (shell, cx) = open_root_with(cx, r#""view":"list","keyHints":true"#, None);
    writable_empty(&shell, cx, 0, 1);
    assert!(
        cx.debug_bounds("fb1-empty-key-hint").is_some(),
        "the empty folder draws its hint"
    );
    let hint = shell.read_with(cx, |shell, cx| {
        shell.surfaces[0]
            .hero
            .as_ref()
            .unwrap()
            .read(cx)
            .painted
            .get("hint")
            .unwrap()
            .text
            .to_string()
    });
    assert_eq!(hint, "Press Ctrl+Shift+N for a new folder.");
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

/// EY-112: switching key hints on over a shown empty folder draws the hint in the metadata ink, and off takes it away.
#[gpui::test]
fn fixchrome_ey112_the_empty_hint_follows_a_live_key_hints_change(cx: &mut TestAppContext) {
    let (shell, cx) = open_root_with(cx, r#""view":"list""#, None);
    writable_empty(&shell, cx, 0, 1);
    assert!(cx.debug_bounds("fb1-empty-key-hint").is_none());
    for (on, drawn) in [(true, true), (false, false)] {
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.change_settings(
                    flea::jsondoc::parse(&format!(r#"{{"keyHints":{on}}}"#)).unwrap(),
                    window,
                    cx,
                );
            })
        });
        // A settings write re-reads the folder; it lands empty again.
        writable_empty(&shell, cx, 0, if on { 2 } else { 3 });
        let (held, saved) = shell.read_with(cx, |shell, cx| {
            (
                shell.surfaces[0]
                    .hero
                    .as_ref()
                    .unwrap()
                    .read(cx)
                    .help()
                    .clone(),
                format!(
                    "{:?}, kind {:?}",
                    shell.launch.settings.data.get("keyHints"),
                    shell.panes[0].as_ref().unwrap().pane.state.kind
                ),
            )
        });
        assert_eq!(
            held.shortcut, drawn,
            "keyHints {on}: the hero holds {:?}, settings say {saved}",
            held.text
        );
        assert_eq!(
            held.text.as_ref(),
            if on {
                "Press Ctrl+Shift+N for a new folder."
            } else {
                "New Folder"
            }
        );
        assert_eq!(
            cx.debug_bounds("fb1-empty-key-hint").is_some(),
            drawn,
            "keyHints {on}"
        );
    }
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.change_settings(
                flea::jsondoc::parse(r#"{"keyHints":true}"#).unwrap(),
                window,
                cx,
            );
        })
    });
    writable_empty(&shell, cx, 0, 4);
    let (hint, metadata) = shell.read_with(cx, |shell, cx| {
        let hero = shell.surfaces[0].hero.as_ref().unwrap().read(cx);
        (
            hero.painted.get("hint").unwrap(),
            hero.painted_ink.unwrap().metadata,
        )
    });
    assert_eq!(hint.text.as_ref(), "Press Ctrl+Shift+N for a new folder.");
    assert_eq!(
        hint.color, metadata,
        "v0.3.12 EmptyState.qml dim: Theme.color.metadata"
    );
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn pb_pane_empty_folder_hint_stays_off_by_default(cx: &mut TestAppContext) {
    let (shell, cx) = open_root_with(cx, r#""view":"list""#, None);
    writable_empty(&shell, cx, 0, 1);
    assert!(cx.debug_bounds("fb1-empty-key-hint").is_none());
    assert!(cx.debug_bounds("fb1-empty-action").is_some());
    shell.read_with(cx, |shell, cx| {
        let hero = shell.surfaces[0].hero.as_ref().unwrap().read(cx);
        let line = hero.painted.get("hint").unwrap();
        assert_eq!(line.text.as_ref(), "New Folder");
        assert_eq!(line.color, hero.painted_ink.unwrap().metadata);
    });
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn empty_help_requires_matching_local_and_writable_answers(cx: &mut TestAppContext) {
    let (shell, cx) = open_root_with(cx, r#""view":"grid","keyHints":true"#, None);
    land(&shell, cx, "/files", vec![], 1);
    for (path, class, writable, shown) in [
        ("/elsewhere", "", Some(true), false),
        ("/files", "", None, false),
        ("/files", "", Some(false), false),
        ("/files", "", Some(true), true),
        ("/files", "network", Some(true), false),
        ("/files", "phone", Some(true), false),
        ("/files", "", Some(true), true),
        ("/files", "", Some(false), false),
    ] {
        shell.update(cx, |shell, cx| {
            let backend = shell.panes[0].as_ref().unwrap().backend.as_ref().unwrap();
            if let Some(writable) = writable {
                backend.test_writable(path, writable);
            }
            shell.list_details(
                0,
                sizes::Reply::Filesystem {
                    path: path.into(),
                    class: class.into(),
                },
                cx,
            );
            cx.notify();
        });
        settle(cx);
        assert_eq!(
            cx.debug_bounds("fb1-empty-key-hint").is_some(),
            shown,
            "{path} {class} {writable:?}"
        );
        assert!(cx.debug_bounds("fb1-empty-action").is_none());
    }
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn empty_help_clears_when_the_listing_becomes_unavailable(cx: &mut TestAppContext) {
    let (shell, cx) = open_root_with(cx, r#""view":"list""#, None);
    writable_empty(&shell, cx, 0, 1);
    shell.update(cx, |shell, cx| {
        let hero = shell.surfaces[0].hero.clone().unwrap();
        let host = shell.panes[0].as_mut().unwrap();
        let local = std::mem::take(&mut host.sizes);
        shell.sync_surfaces(0, cx);
        assert!(hero.read(cx).help().text.is_empty(), "unknown storage");
        shell.panes[0].as_mut().unwrap().sizes = local;
        for state in ["search", "filter", "recent", "stopped", "pending", "ready"] {
            let host = shell.panes[0].as_mut().unwrap();
            host.search.owner.session.running = state == "search";
            host.filter.shown = (state == "filter").then(Default::default);
            host.recent.on = state == "recent";
            host.stopped = state == "stopped";
            if state == "pending" {
                host.pane.begin("/other".into(), Default::default(), 0);
            } else if state == "ready" {
                host.pane.swap.pending = None;
            }
            shell.sync_surfaces(0, cx);
            assert_eq!(
                hero.read(cx).help().text.is_empty(),
                state != "ready",
                "{state}"
            );
        }
    });
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn empty_help_tracks_live_key_overrides_on_the_same_hero(cx: &mut TestAppContext) {
    let (shell, cx) = open_root_with(cx, r#""view":"list","keyHints":true"#, None);
    writable_empty(&shell, cx, 0, 1);
    for (bindings, expected) in [
        (
            "[[preset]]\nname = \"vim\"\nmods = \"ctrlshift\"\nkey = \"K\"\naction = \"newFolder\"\n",
            "Press Ctrl+Shift+N for a new folder.",
        ),
        (
            "[[ctrlshift]]\nkey = \"K\"\naction = \"newFolder\"\n",
            "Press Ctrl+Shift+K for a new folder.",
        ),
        (
            "[[ctrlshift]]\nkey = \"N\"\naction = \"none\"\nreplaces = \"newFolder\"\n",
            "New Folder",
        ),
        (
            "[[ctrlshift]]\nkey = \"N\"\naction = \"settings\"\nreplaces = \"newFolder\"\n",
            "New Folder",
        ),
        ("", "Press Ctrl+Shift+N for a new folder."),
    ] {
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                crate::window::user_keys::test_fixture::seed(shell, cx);
                shell.user_keys.facts.keys = flea::keys::user::parse(bindings);
                shell.user_keys_changed(window, cx);
            });
        });
        settle(cx);
        shell.read_with(cx, |shell, cx| {
            let hero = shell.surfaces[0].hero.as_ref().unwrap().read(cx);
            assert_eq!(hero.painted.get("hint").unwrap().text.as_ref(), expected);
        });
        assert_eq!(
            cx.debug_bounds("fb1-empty-key-hint").is_some(),
            expected != "New Folder"
        );
    }
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn empty_help_follows_focus_and_suspends_for_other_pane_transfers(cx: &mut TestAppContext) {
    let (shell, cx) = open_root_with(cx, r#""view":"dual""#, None);
    for side in 0..2 {
        writable_empty(&shell, cx, side, 1);
    }
    let shown = |cx: &mut VisualTestContext| {
        settle(cx);
        shell.read_with(cx, |shell, cx| {
            [0, 1].map(|side| {
                !shell.surfaces[side]
                    .hero
                    .as_ref()
                    .unwrap()
                    .read(cx)
                    .help()
                    .text
                    .is_empty()
            })
        })
    };
    assert_eq!(shown(cx), [true, false]);
    shell.update(cx, |shell, cx| {
        shell.focus_side = 1;
        cx.notify();
    });
    assert_eq!(shown(cx), [false, true]);
    shell.read_with(cx, |shell, _| {
        let backend = shell.panes[0].as_ref().unwrap().backend.as_ref().unwrap();
        backend
            .operation(
                r#"{"c":"transfer","op":"copy","paths":["/home/a"],"dest":"/home/b"}"#.into(),
            )
            .unwrap();
    });
    assert_eq!(shown(cx), [false, false]);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let backend = shell.panes[0].as_ref().unwrap().backend.as_ref().unwrap();
            backend.test_answered(r#"{"t":"error","where":"transfer","path":"","msg":"busy"}"#);
            let view = shell.operation_overlay(0, window, cx).unwrap();
            view.update(cx, |view, _| view.model.wire.transfer.running = true);
        });
    });
    assert_eq!(shown(cx), [false, false]);
    shell.update(cx, |shell, cx| {
        shell
            .operation_view(0)
            .unwrap()
            .update(cx, |view, _| view.model.wire.transfer.running = false);
    });
    assert_eq!(shown(cx), [false, true]);
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn pb_pane_global_sort_is_saved_after_landing_with_remember_sort_off(cx: &mut TestAppContext) {
    let (shell, cx) = open_root_with(cx, r#""view":"list","rememberSort":false"#, None);
    land(&shell, cx, "/files", vec![row("folder", true)], 1);
    cx.simulate_keystrokes("s");
    let before = shell.read_with(cx, |shell, _| {
        shell.panes[0]
            .as_ref()
            .unwrap()
            .nav
            .writer
            .borrow()
            .patches
            .clone()
    });
    assert!(
        !before.iter().any(|patch| patch.contains("\"sort\"")),
        "an unlanded order is not persisted"
    );
    land(&shell, cx, "/files", vec![row("folder", true)], 2);
    let patches = shell.read_with(cx, |shell, _| {
        shell.panes[0]
            .as_ref()
            .unwrap()
            .nav
            .writer
            .borrow()
            .patches
            .clone()
    });
    assert!(
        patches
            .iter()
            .any(|patch| patch == r#"{"sort":{"key":"size","reverse":false}}"#),
        "landed sort patches: {patches:?}"
    );
    cx.simulate_keystrokes("enter");
    land(&shell, cx, "/files/folder", vec![row("file", false)], 3);
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.panes[0]
            .as_ref()
            .unwrap()
            .nav
            .drawn_order()
            .key),
        "size"
    );
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn pb_pane_remembered_sort_does_not_replace_the_global_default(cx: &mut TestAppContext) {
    let (shell, cx) = open_root_with(cx, r#""view":"list","rememberSort":true"#, None);
    land(&shell, cx, "/files", vec![row("folder", true)], 1);
    cx.simulate_keystrokes("s");
    land(&shell, cx, "/files", vec![row("folder", true)], 2);
    let patches = shell.read_with(cx, |shell, _| {
        shell.panes[0]
            .as_ref()
            .unwrap()
            .nav
            .writer
            .borrow()
            .patches
            .clone()
    });
    assert!(patches
        .iter()
        .any(|patch| patch.contains("\"folderSorts\"")));
    assert!(!patches.iter().any(|patch| patch.contains("\"sort\"")));
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}
