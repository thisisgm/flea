//! End-to-end GPUI tests for bound dynamic flyouts: taildrop/airdrop/flux, runScript, hidden compress, hidden openWith (#870).
use super::super::{
    menus_tests::{answer, deliver, home, reply, settle},
    test_shell::{land, open_root, sent, set_cursor},
};
use super::expose_commands_e2e_tests::{bind, capture_id, seed_builtin_plugins};
use crate::{
    g2::send_share::{seams::Wire, ProviderSend},
    state::Shell,
};
use flea::{jsondoc, ui_logic_send_share::providers::Facts};
use gpui::{Entity, TestAppContext, VisualTestContext};

const FILE: u32 = 0o100644;
const TD_READY: &str = r#"{"BackendState":"Running","Self":{"Capabilities":["https://tailscale.com/cap/file-sharing"]},"Peer":{"box1":{"HostName":"Box1","DNSName":"box1.invalid.","Online":true,"TaildropTarget":1}}}"#;

struct NoWire;
impl Wire for NoWire {
    fn send(&self, _: String) -> bool {
        true
    }
}

fn flyout_action(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<String> {
    shell.read_with(cx, |s, _| {
        s.menu
            .menu
            .borrow()
            .flyout
            .as_ref()
            .map(|f| f.action.clone())
    })
}

#[gpui::test]
fn bound_taildrop_routes_to_plugin_send_and_waits_for_in_flight_peers(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    seed_builtin_plugins(&shell, &mut cx);
    land(&shell, &mut cx, "/files", home(), 1);
    set_cursor(&shell, &mut cx, 2); // notes.txt
    bind(
        &shell,
        &mut cx,
        "[[ctrlshift]]\nkey = \"S\"\naction = \"taildrop\"\n",
    );

    // 1. Cached peer: bound taildrop opens plugin-send:flea.tailscale flyout immediately.
    shell.update_in(&mut cx, |s, _, _| {
        let mut sender = ProviderSend::default();
        sender.menu_opened(
            &NoWire,
            &Facts {
                tailscale_command: "/fixture/tailscale".into(),
                send_command: "/fixture/send".into(),
                ..Default::default()
            },
            None,
            &[],
            0,
        );
        sender.taildrop_done(1, 0, TD_READY, "", &s.locale.catalog);
        s.menu.providers.sides[0] = sender;
    });
    cx.simulate_keystrokes("ctrl-shift-s");
    answer(&shell, &mut cx, &[FILE]);
    assert_eq!(
        flyout_action(&shell, &mut cx).as_deref(),
        Some("plugin-send:flea.tailscale"),
        "taildrop key must open the plugin-send:flea.tailscale flyout"
    );
    shell.update_in(&mut cx, |s, window, cx| s.retire_menu(window, cx));

    // 2. In-flight peer discovery: waits while td_checking is true, then opens when peers land.
    shell.update_in(&mut cx, |s, _, _| {
        let mut sender = ProviderSend::default();
        sender.menu_opened(
            &NoWire,
            &Facts {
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
    assert!(
        shell.read_with(&cx, |s, _| s.menu.captured.is_some()),
        "taildrop must wait while peer discovery is in flight instead of refusing"
    );
    shell.update_in(&mut cx, |s, window, cx| {
        let catalog = s.locale.catalog.clone();
        s.menu.providers.asked[0] = 0;
        s.menu.providers.sides[0].taildrop_done(1, 0, TD_READY, "", &catalog);
        s.provider_refresh(window, cx);
    });
    settle(&mut cx);
    assert_eq!(
        flyout_action(&shell, &mut cx).as_deref(),
        Some("plugin-send:flea.tailscale"),
        "taildrop flyout must open once peers land"
    );

    // 3. airdrop and flux plugin-send rows open their flyout with the real plugin-send action.
    for (key_action, plugin_action) in [
        ("airdrop", "plugin-send:flea.airdrop"),
        ("flux", "plugin-send:flea.flux"),
    ] {
        let mut row = flea::ui_logic_context_menus::Entry::row(
            key_action,
            flea::ui_logic_context_menus::Text::Data(key_action.into()),
            "send",
        );
        row.action = plugin_action.into();
        row.submenu = Some(vec![flea::ui_logic_context_menus::Entry::leaf(
            "peer1",
            flea::ui_logic_context_menus::Text::Data("Peer 1".into()),
        )]);
        shell.update_in(&mut cx, |s, window, _| {
            let list = s.panes[0].as_ref().unwrap().list.borrow();
            let env = s.menu_env(&list.typeface);
            let mut menu = s.menu.menu.borrow_mut();
            menu.open(
                crate::g2::context_menus::menu::Face::File,
                vec![row],
                (10., 10.),
                flea::ui_logic_context_menus::fit::Rect {
                    x: 0.,
                    y: 0.,
                    w: 800.,
                    h: 600.,
                },
                "id",
                &env,
                window,
            );
            let outcome = menu.open_submenu_for(key_action, false, &env, window);
            assert_eq!(outcome, crate::g2::context_menus::menu::Outcome::Redraw);
            assert_eq!(
                menu.flyout.as_ref().map(|f| f.action.as_str()),
                Some(plugin_action),
                "{key_action} must open flyout with real action {plugin_action}"
            );
        });
    }
    shell.update(&mut cx, |s, _| s.stop_for_app_quit());
}

#[gpui::test]
fn bound_run_script_discovers_under_shipped_hidden_and_runs_selected_script(
    cx: &mut TestAppContext,
) {
    for hidden_json in [
        r#"{"menu":{"hidden":["runScript"]}}"#,
        r#"{"menu":{"hidden":["runScript","actions"]}}"#,
    ] {
        let (shell, mut cx) = open_root(cx, "default");
        shell.update(&mut cx, |s, _| {
            s.launch.settings.data = jsondoc::parse(hidden_json).unwrap();
        });
        land(&shell, &mut cx, "/files", home(), 1);
        set_cursor(&shell, &mut cx, 2);
        bind(
            &shell,
            &mut cx,
            "[[ctrlshift]]\nkey = \"R\"\naction = \"runScript\"\n",
        );

        let _ = sent();
        cx.simulate_keystrokes("ctrl-shift-r");
        let id = capture_id(&shell, &mut cx);
        assert!(id > 0, "runScript must capture under {hidden_json}");
        deliver(
            &shell,
            &mut cx,
            &format!(
                r#"{{"t":"menuaction","id":{id},"op":"snapshot","ok":true,"kinds":[{FILE}]}}"#
            ),
        );
        let after_snap = sent();
        assert!(
            after_snap.iter().any(|l| l.contains(r#""action":"__menuScripts""#)),
            "discover_menu must query __menuScripts for bound runScript ({hidden_json}): {after_snap:?}"
        );
        deliver(
            &shell,
            &mut cx,
            &format!(
                r#"{{"t":"menuaction","id":{id},"op":"validate","ok":true,"action":"__menuScripts","paths":["/files/notes.txt"]}}"#
            ),
        );
        let after_val = sent();
        assert!(
            after_val
                .iter()
                .any(|l| l.contains(r#""c":"actions""#) && l.contains(r#""op":"list""#)),
            "expected actions list request: {after_val:?}"
        );
        deliver(
            &shell,
            &mut cx,
            &format!(
                r#"{{"t":"actions","id":{id},"actions":[{{"id":"custom:fmt","name":"Format","mode":"run","script":false,"mime":["text/plain"]}},{{"id":"script:hello","name":"Hello","mode":"run","script":true,"mime":[]}}]}}"#
            ),
        );
        reply(
            &shell,
            &mut cx,
            &format!(
                r#"{{"t":"menuaction","id":{id},"op":"applications","ok":true,"applications":[]}}"#
            ),
        );
        assert_eq!(
            flyout_action(&shell, &mut cx).as_deref(),
            Some("runScript"),
            "runScript must open scripts flyout and not be swallowed by actions ({hidden_json})"
        );

        let _ = sent();
        cx.simulate_keystrokes("enter");
        settle(&mut cx);
        let val_req = sent();
        assert!(
            val_req.iter().any(|l| l.contains(r#""op":"validate""#)
                && l.contains(r#""action":"runScript:script:hello""#)),
            "Enter in runScript flyout must validate script:hello: {val_req:?}"
        );
        reply(
            &shell,
            &mut cx,
            &format!(
                r#"{{"t":"menuaction","id":{id},"op":"validate","ok":true,"action":"runScript:script:hello","paths":["/files/notes.txt"]}}"#
            ),
        );
        let run_req = sent();
        assert!(
            run_req.iter().any(|l| l.contains(r#""c":"actions""#)
                && l.contains(r#""op":"run""#)
                && l.contains(r#""action":"script:hello""#)),
            "expected actions run for script:hello: {run_req:?}"
        );
        assert!(shell.read_with(&cx, |s, _| s.menu.captured.is_none()));
        shell.update(&mut cx, |s, _| s.stop_for_app_quit());
    }
}

#[gpui::test]
fn hidden_compress_stays_open_across_refresh_and_closes_safely_if_row_vanishes(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx) = open_root(cx, "default");
    shell.update(&mut cx, |s, _| {
        s.launch.settings.data = jsondoc::parse(r#"{"menu":{"hidden":["compress"]}}"#).unwrap();
    });
    land(&shell, &mut cx, "/files", home(), 1);
    reply(
        &shell,
        &mut cx,
        r#"{"t":"formats","archive":["zip","tar"],"extract":{"archive":true,"sevenZip":false,"zip":true}}"#,
    );
    set_cursor(&shell, &mut cx, 2);
    bind(
        &shell,
        &mut cx,
        "[[ctrlshift]]\nkey = \"J\"\naction = \"compress\"\n",
    );

    // 1. Hidden compress opens its flyout, survives a refresh, and Enter validates compress:zip (never openTerminal).
    cx.simulate_keystrokes("ctrl-shift-j");
    answer(&shell, &mut cx, &[FILE]);
    assert_eq!(flyout_action(&shell, &mut cx).as_deref(), Some("compress"));
    shell.update_in(&mut cx, |s, window, cx| s.provider_refresh(window, cx));
    settle(&mut cx);
    assert_eq!(
        flyout_action(&shell, &mut cx).as_deref(),
        Some("compress"),
        "hidden compress flyout must stay open across menu refresh"
    );
    let _ = sent();
    cx.simulate_keystrokes("enter");
    settle(&mut cx);
    let lines = sent();
    assert!(
        lines
            .iter()
            .any(|l| l.contains(r#""op":"validate""#) && l.contains(r#""action":"compress:zip""#)),
        "Enter must validate compress:zip: {lines:?}"
    );
    assert!(
        !lines.iter().any(|l| l.contains("openTerminal")),
        "Enter must NEVER validate openTerminal: {lines:?}"
    );
    shell.update_in(&mut cx, |s, window, cx| s.retire_menu(window, cx));

    // 2. If compress row disappears during refresh, whole menu closes cleanly so Enter never runs openTerminal.
    cx.simulate_keystrokes("ctrl-shift-j");
    answer(&shell, &mut cx, &[FILE]);
    assert_eq!(flyout_action(&shell, &mut cx).as_deref(), Some("compress"));
    shell.update_in(&mut cx, |s, window, cx| {
        s.output.archive[0] = Some(Vec::new());
        s.provider_refresh(window, cx);
    });
    settle(&mut cx);
    assert!(
        !shell.read_with(&cx, |s, _| s.menu_opened()),
        "menu must close if a key-opened hidden flyout loses its parent row"
    );
    assert!(shell.read_with(&cx, |s, _| s.menu.captured.is_none()));
    shell.update(&mut cx, |s, _| s.stop_for_app_quit());
}

#[gpui::test]
fn hidden_open_with_canonical_openwith_id_opens_and_validates(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    shell.update(&mut cx, |s, _| {
        s.launch.settings.data = jsondoc::parse(r#"{"menu":{"hidden":["openwith"]}}"#).unwrap();
    });
    land(&shell, &mut cx, "/files", home(), 1);
    set_cursor(&shell, &mut cx, 2);
    bind(
        &shell,
        &mut cx,
        "[[ctrlshift]]\nkey = \"O\"\naction = \"openWith\"\n",
    );

    cx.simulate_keystrokes("ctrl-shift-o");
    let id = capture_id(&shell, &mut cx);
    assert!(id > 0);
    deliver(
        &shell,
        &mut cx,
        &format!(r#"{{"t":"menuaction","id":{id},"op":"snapshot","ok":true,"kinds":[{FILE}]}}"#),
    );
    reply(
        &shell,
        &mut cx,
        &format!(
            r#"{{"t":"menuaction","id":{id},"op":"applications","ok":true,"applications":[{{"id":"gedit.desktop","label":"Text Editor","icon":"text-editor","default":true}}]}}"#
        ),
    );
    assert_eq!(
        flyout_action(&shell, &mut cx).as_deref(),
        Some("openWith"),
        "bound openWith must open even when openwith is in menu.hidden"
    );

    let _ = sent();
    cx.simulate_keystrokes("enter");
    settle(&mut cx);
    let lines = sent();
    assert!(
        lines.iter().any(|l| l.contains(r#""op":"validate""#)
            && l.contains(r#""action":"openWith:gedit.desktop""#)),
        "Enter in hidden openWith flyout must validate openWith:gedit.desktop: {lines:?}"
    );
    shell.update(&mut cx, |s, _| s.stop_for_app_quit());
}
