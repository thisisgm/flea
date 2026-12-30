//! End-to-end GPUI tests for read-only/Recent/virtual folder refusals and plugin guards (#870).
use super::super::{
    menus_tests::{answer, deliver, entry, home, settle},
    test_shell::{land, open_root, sent, set_cursor},
};
use super::expose_commands_e2e_tests::{bind, capture_id, seed_builtin_plugins, snap};
use gpui::{TestAppContext, VisualTestContext};

const DIR: u32 = 0o040755;
const FILE: u32 = 0o100644;

#[gpui::test]
fn readonly_recent_and_virtual_folders_refuse_ineligible_bound_actions(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", home(), 1);
    set_cursor(&shell, &mut cx, 2);
    bind(
        &shell,
        &mut cx,
        "[[ctrlshift]]\nkey = \"R\"\naction = \"copyRelative\"\n\
         [[ctrlshift]]\nkey = \"F\"\naction = \"addFavourite\"\n\
         [[ctrlshift]]\nkey = \"B\"\naction = \"pasteAs\"\n\
         [[ctrlshift]]\nkey = \"T\"\naction = \"trash\"\n",
    );

    // 1. Recent folder refuses copyRelative, addFavourite, and pasteAs.
    shell.update(&mut cx, |s, _| {
        s.panes[0].as_mut().unwrap().recent.on = true
    });
    let _ = sent();
    cx.simulate_keystrokes("ctrl-shift-r");
    settle(&mut cx);
    assert!(!sent().iter().any(|l| l.contains(r#""c":"paths""#)));
    cx.simulate_keystrokes("ctrl-shift-f");
    settle(&mut cx);
    let favs = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, _| {
            format!(
                "{:?}",
                flea::ui_logic_settings_pages::pages::at(
                    &s.launch.settings.data,
                    &["places", "favourites"]
                )
            )
        })
    };
    assert!(!favs(&mut cx).contains("/files"));
    cx.simulate_keystrokes("ctrl-shift-b");
    settle(&mut cx);
    assert!(!shell.read_with(&cx, |s, _| s.menu_opened()));

    // 2. Virtual place refuses addFavourite cleanly.
    shell.update_in(&mut cx, |s, window, cx| {
        s.panes[0].as_mut().unwrap().recent.on = false;
        let _ = s.step(
            0,
            crate::window::navigate::Step::OpenPlace("trash://".into()),
            window,
            cx,
        );
    });
    land(&shell, &mut cx, "trash://", vec![entry("alpha", DIR)], 3);
    set_cursor(&shell, &mut cx, 0);
    cx.simulate_keystrokes("ctrl-shift-f");
    settle(&mut cx);
    assert!(!favs(&mut cx).contains("trash://"));

    // 3. Genuinely non-writable folder refuses otherwise eligible pasteAs and trash without sending any write request.
    shell.update_in(&mut cx, |s, window, cx| {
        let _ = s.step(
            0,
            crate::window::navigate::Step::Open("/ro".into()),
            window,
            cx,
        );
    });
    land(&shell, &mut cx, "/ro", vec![entry("notes.txt", FILE)], 4);
    set_cursor(&shell, &mut cx, 0);
    deliver(
        &shell,
        &mut cx,
        r#"{"t":"clip","op":"changed","clip":"copy","paths":["/src/a.txt"],"token":"tok"}"#,
    );
    shell.update(&mut cx, |s, _| {
        s.panes[0]
            .as_ref()
            .unwrap()
            .backend
            .as_ref()
            .unwrap()
            .test_writable("/ro", false);
    });
    let _ = sent();
    cx.simulate_keystrokes("ctrl-shift-b");
    answer(&shell, &mut cx, &[FILE]);
    cx.simulate_keystrokes("enter");
    settle(&mut cx);
    assert!(!shell.read_with(&cx, |s, _| s.menu_opened()));
    assert!(shell.read_with(&cx, |s, _| s.menu.captured.is_none()));
    let lines = sent();
    assert!(
        !lines.iter().any(|l| l.contains(r#""op":"validate""#)
            || l.contains(r#""c":"paste""#)
            || l.contains(r#""c":"link""#)),
        "read-only folder must not validate or send paste writes: {lines:?}"
    );
    let _ = sent();
    cx.simulate_keystrokes("ctrl-shift-t");
    settle(&mut cx);
    let lines = sent();
    assert!(
        !lines.iter().any(|l| l.contains(r#""c":"trash""#)),
        "read-only folder must not send a trash write request: {lines:?}"
    );
    // Flipping /ro writable proves both operations are otherwise eligible here.
    shell.update(&mut cx, |s, _| {
        s.panes[0]
            .as_ref()
            .unwrap()
            .backend
            .as_ref()
            .unwrap()
            .test_writable("/ro", true);
    });
    let _ = sent();
    cx.simulate_keystrokes("ctrl-shift-b");
    answer(&shell, &mut cx, &[FILE]);
    cx.simulate_keystrokes("enter");
    settle(&mut cx);
    let lines = sent();
    assert!(
        lines
            .iter()
            .any(|l| l.contains(r#""op":"validate""#)
                && l.contains(r#""action":"pasteAs:pasteLink""#)),
        "writable folder must validate pasteAs:pasteLink: {lines:?}"
    );
    shell.update_in(&mut cx, |s, window, cx| s.retire_menu(window, cx));
    let _ = sent();
    cx.simulate_keystrokes("ctrl-shift-t");
    settle(&mut cx);
    assert!(
        sent().iter().any(|l| l.contains(r#""c":"trash""#)),
        "writable folder must allow the same trash operation"
    );
    shell.update(&mut cx, |s, _| s.stop_for_app_quit());
}

#[gpui::test]
fn bound_add_to_shelf_works_in_fresh_window_without_prior_menu(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    shell.update_in(&mut cx, |s, window, cx| {
        s.launch.settings.data = flea::uistate::from_file(r#"{"shelf":{"enabled":true}}"#);
        s.follow_plugins(window, cx);
        let host = s.plugins.host.clone().unwrap();
        let data = s.launch.settings.data.clone();
        host.update(cx, |host, cx| {
            host.plugins = flea::ui_logic_plugin_settings::builtin::plugins(&data).collect();
            cx.notify();
        });
    });
    settle(&mut cx);
    // Fresh window: no menu has opened and prepare_plugin_menu has never run.
    assert!(shell.read_with(&cx, |s, _| s
        .declared_menu_plugins("shelf")
        .next()
        .is_none()));
    land(&shell, &mut cx, "/files", home(), 1);
    set_cursor(&shell, &mut cx, 2);
    bind(
        &shell,
        &mut cx,
        "[[ctrlshift]]\nkey = \"S\"\naction = \"addToShelf\"\n",
    );

    let _ = sent();
    cx.simulate_keystrokes("ctrl-shift-s");
    let id = capture_id(&shell, &mut cx);
    assert!(
        id > 0,
        "bound addToShelf must capture in a fresh window before any menu opens"
    );
    answer(&shell, &mut cx, &[FILE]);
    let lines = sent();
    assert!(
        lines
            .iter()
            .any(|l| l.contains(r#""op":"validate""#) && l.contains(r#""action":"addToShelf""#)),
        "expected addToShelf validation in fresh window: {lines:?}"
    );
    shell.update_in(&mut cx, |s, window, cx| s.retire_menu(window, cx));

    // When Shelf is switched off, the bound key refuses without opening a capture.
    shell.update(&mut cx, |s, _| {
        s.launch.settings.data = flea::uistate::from_file(r#"{"shelf":{"enabled":false}}"#);
    });
    let _ = sent();
    cx.simulate_keystrokes("ctrl-shift-s");
    assert_eq!(capture_id(&shell, &mut cx), 0);
    assert!(!sent().iter().any(|l| l.contains(r#""op":"snapshot""#)));
    shell.update(&mut cx, |s, _| s.stop_for_app_quit());
}

#[gpui::test]
fn hidden_taildrop_and_dropbox_survive_plugin_host_notify_while_waiting(cx: &mut TestAppContext) {
    struct NoWire;
    impl crate::g2::send_share::seams::Wire for NoWire {
        fn send(&self, _: String) -> bool {
            true
        }
    }
    const TD_READY: &str = r#"{"BackendState":"Running","Self":{"Capabilities":["https://tailscale.com/cap/file-sharing"]},"Peer":{"box1":{"HostName":"Box1","DNSName":"box1.invalid.","Online":true,"TaildropTarget":1}}}"#;

    let (shell, mut cx) = open_root(cx, "default");
    seed_builtin_plugins(&shell, &mut cx);
    shell.update(&mut cx, |s, _| {
        s.launch.settings.data =
            flea::jsondoc::parse(r#"{"menu":{"hidden":["taildrop","dropbox"]}}"#).unwrap();
    });
    land(&shell, &mut cx, "/files", home(), 1);
    set_cursor(&shell, &mut cx, 2);
    bind(
        &shell,
        &mut cx,
        "[[ctrlshift]]\nkey = \"S\"\naction = \"taildrop\"\n\
         [[ctrlshift]]\nkey = \"D\"\naction = \"dropbox\"\n",
    );

    // 1. Hidden taildrop: plugin host notify during peer wait must not re-hide and refuse it.
    shell.update_in(&mut cx, |s, _, _| {
        let mut sender = crate::g2::send_share::ProviderSend::default();
        sender.menu_opened(
            &NoWire,
            &flea::ui_logic_send_share::providers::Facts {
                tailscale_command: "/fixture/tailscale".into(),
                send_command: "/fixture/send".into(),
                ..Default::default()
            },
            None,
            &[],
            0,
        );
        s.menu.providers.sides[0] = sender;
    });
    cx.simulate_keystrokes("ctrl-shift-s");
    let id = capture_id(&shell, &mut cx);
    assert!(id > 0);
    answer(&shell, &mut cx, &[FILE]);
    shell.update_in(&mut cx, |s, _, cx| {
        s.plugins
            .host
            .clone()
            .unwrap()
            .update(cx, |_, cx| cx.notify());
    });
    cx.run_until_parked();
    assert!(
        shell.read_with(&cx, |s, _| s.menu.captured.is_some()),
        "hidden taildrop must stay alive across plugin host notify while waiting"
    );
    shell.update_in(&mut cx, |s, window, cx| {
        let catalog = s.locale.catalog.clone();
        s.menu.providers.asked[0] = 0;
        s.menu.providers.sides[0].taildrop_done(1, 0, TD_READY, "", &catalog);
        s.provider_refresh(window, cx);
    });
    settle(&mut cx);
    assert_eq!(
        shell
            .read_with(&cx, |s, _| {
                s.menu
                    .menu
                    .borrow()
                    .flyout
                    .as_ref()
                    .map(|f| f.action.clone())
            })
            .as_deref(),
        Some("plugin-send:flea.tailscale"),
        "hidden taildrop flyout must open after plugin host notify"
    );
    shell.update_in(&mut cx, |s, window, cx| s.retire_menu(window, cx));

    // 2. Hidden dropbox: plugin host notify during destination wait must not re-hide and refuse it.
    let formats_json = |id: u64| {
        format!(
            r#"{{"t":"formats","id":{id},"archive":[],"providers":{{"dropbox":{{"installed":true,"command":"/fixture/dropbox"}},"dropboxInfo":"{{\"personal\":{{\"path\":\"/Dropbox\"}}}}"}}}}"#
        )
    };
    let _ = sent();
    cx.simulate_keystrokes("ctrl-shift-d");
    let id = capture_id(&shell, &mut cx);
    assert!(id > 0);
    snap(&shell, &mut cx, id, &FILE.to_string());
    deliver(&shell, &mut cx, &formats_json(id));
    shell.update_in(&mut cx, |s, _, cx| {
        s.plugins
            .host
            .clone()
            .unwrap()
            .update(cx, |_, cx| cx.notify());
    });
    cx.run_until_parked();
    deliver(
        &shell,
        &mut cx,
        &format!(r#"{{"t":"menuaction","id":{id},"op":"providerDestination","ok":true}}"#),
    );
    deliver(&shell, &mut cx, &formats_json(id));
    shell.update_in(&mut cx, |s, window, cx| {
        for gen_id in 1..=4 {
            s.plugin_fixture_dropbox(gen_id, "Up to date");
        }
        s.provider_refresh(window, cx);
    });
    let validated = sent();
    assert!(
        validated
            .iter()
            .any(|l| l.contains(r#""op":"validate""#) && l.contains(r#""action":"dropbox""#)),
        "hidden dropbox must still validate after plugin host notify: {validated:?}"
    );
    shell.update(&mut cx, |s, _| s.stop_for_app_quit());
}
