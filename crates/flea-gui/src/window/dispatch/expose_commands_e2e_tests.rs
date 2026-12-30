//! End-to-end GPUI tests for bound tag, compare, dropbox/sharelink, unloaded cursor, and folder refusals (#870).
use super::super::{
    menus_tests::{deliver, entry, home, reply, settle},
    test_shell::{land, open_root, sent, set_cursor, status},
};
use crate::{state::Shell, window::user_keys::test_fixture};
use flea::keys::user;
use gpui::{Entity, TestAppContext, VisualTestContext};

const FILE: u32 = 0o100644;

pub(super) fn bind(shell: &Entity<Shell>, cx: &mut VisualTestContext, toml: &str) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            test_fixture::seed(shell, cx);
            shell.user_keys.facts.keys = user::parse(toml);
            shell.user_keys_changed(window, cx);
        });
    });
}

pub(super) fn capture_id(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> u64 {
    shell.read_with(cx, |s, _| s.menu.captured.as_ref().map_or(0, |c| c.id))
}

pub(super) fn snap(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: u64, kinds: &str) {
    deliver(
        shell,
        cx,
        &format!(r#"{{"t":"menuaction","id":{id},"op":"snapshot","ok":true,"kinds":[{kinds}]}}"#),
    );
}

pub(super) fn seed_builtin_plugins(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| {
        shell.prepare_plugin_menu(window, cx);
        let host = shell.plugins.host.clone().unwrap();
        host.update(cx, |host, cx| {
            if host.plugins.is_empty() {
                host.plugins = flea::ui_logic_plugin_settings::builtin::manifests()
                    .into_iter()
                    .map(
                        |(manifest, enabled)| flea::ui_logic_plugin_settings::wire::Plugin {
                            manifest,
                            enabled,
                            source: flea::ui_logic_plugin_settings::wire::Source::Builtin,
                            failure: None,
                            identity: String::new(),
                            mark_path: String::new(),
                            settings: Vec::new(),
                            shelf: None,
                        },
                    )
                    .collect();
                cx.notify();
            }
        });
    });
    settle(cx);
}

#[gpui::test]
fn bound_tag1_and_clear_tags_retire_menu_so_next_bound_action_works(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", home(), 1);
    set_cursor(&shell, &mut cx, 2);
    bind(
        &shell,
        &mut cx,
        "[[ctrlshift]]\nkey = \"1\"\naction = \"tag1\"\n\
         [[ctrlshift]]\nkey = \"X\"\naction = \"clearTags\"\n\
         [[ctrlshift]]\nkey = \"M\"\naction = \"moveTo\"\n",
    );

    // 1. Bound tag1 writes tag and cleanly retires the headless capture and watch gate.
    let _ = sent();
    cx.simulate_keystrokes("ctrl-shift-1");
    let id = capture_id(&shell, &mut cx);
    assert!(id > 0);
    snap(&shell, &mut cx, id, &FILE.to_string());
    let _ = sent();
    reply(
        &shell,
        &mut cx,
        &format!(
            r#"{{"t":"menuaction","op":"validate","id":{id},"ok":true,"action":"tags:tag1","paths":["/files/notes.txt"]}}"#
        ),
    );
    let lines = sent();
    assert!(lines
        .iter()
        .any(|l| l.contains(r#""c":"settags""#) && l.contains(r#""tag":"Red""#)));
    assert!(lines.iter().any(|l| l.contains(r#""op":"close""#)));
    shell.read_with(&cx, |s, _| {
        assert!(s.menu.captured.is_none(), "captured must be cleared");
        assert!(!s.menu_opened() && !s.menu.from_sheet);
        let gate = s.panes[0].as_ref().unwrap().nav.gate;
        assert!(!gate.menu_open && !gate.menu_pending);
    });
    reply(&shell, &mut cx, r#"{"t":"settagged","ok":1,"op":"add"}"#);
    assert!(!status(&shell, &mut cx).is_empty());

    // 2. Bound clearTags works immediately after tag1 and retires cleanly.
    let _ = sent();
    cx.simulate_keystrokes("ctrl-shift-x");
    let id = capture_id(&shell, &mut cx);
    assert!(id > 0, "clearTags must capture after tag1");
    snap(&shell, &mut cx, id, &FILE.to_string());
    let _ = sent();
    reply(
        &shell,
        &mut cx,
        &format!(
            r#"{{"t":"menuaction","op":"validate","id":{id},"ok":true,"action":"tags:__clear__","paths":["/files/notes.txt"]}}"#
        ),
    );
    assert!(sent()
        .iter()
        .any(|l| l.contains(r#""c":"settags""#) && l.contains(r#""op":"clear""#)));
    assert!(shell.read_with(&cx, |s, _| s.menu.captured.is_none()));

    // 3. Subsequent bound moveTo works without any lockout.
    cx.simulate_keystrokes("ctrl-shift-m");
    let id = capture_id(&shell, &mut cx);
    assert!(id > 0, "moveTo must capture after tags");
    snap(&shell, &mut cx, id, &FILE.to_string());
    reply(
        &shell,
        &mut cx,
        &format!(
            r#"{{"t":"menuaction","op":"validate","id":{id},"ok":true,"action":"moveTo","paths":["/files/notes.txt"]}}"#
        ),
    );
    assert!(shell.read_with(&cx, |s, cx| s
        .operation_view(0)
        .is_some_and(|v| v.read(cx).model.open())));
    shell.update(&mut cx, |s, _| s.stop_for_app_quit());
}

#[gpui::test]
fn bound_compare_waits_for_snapshot_and_cancels_on_focus_change(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", home(), 1);
    bind(
        &shell,
        &mut cx,
        "[[ctrlshift]]\nkey = \"K\"\naction = \"compare\"\n",
    );
    shell.update(&mut cx, |s, _| {
        let host = s.panes[0].as_mut().unwrap();
        host.pane.cursor = 2;
        *host.selected = vec![2, 3];
    });

    let _ = sent();
    cx.simulate_keystrokes("ctrl-shift-k");
    let id = capture_id(&shell, &mut cx);
    assert!(id > 0, "compare must wait for snapshot");
    assert!(!sent().iter().any(|l| l.contains(r#""op":"validate""#)));

    snap(&shell, &mut cx, id, &format!("{FILE},{FILE}"));
    let after = sent();
    assert!(
        after
            .iter()
            .any(|l| l.contains(r#""op":"validate""#) && l.contains(r#""action":"compare""#)),
        "expected compare validation after snapshot: {after:?}"
    );
    reply(
        &shell,
        &mut cx,
        &format!(
            r#"{{"t":"menuaction","op":"validate","id":{id},"ok":true,"action":"compare","paths":["/files/notes.txt","/files/todo.md"]}}"#
        ),
    );
    assert!(shell.read_with(&cx, |s, _| s.menu.captured.is_none()));

    // Close compare preview, then verify focus switch while waiting cancels cleanly.
    cx.simulate_keystrokes("escape");
    settle(&mut cx);
    cx.update(|window, cx| {
        let focus = shell.read(cx).focus.clone();
        window.focus(&focus, cx);
    });
    cx.simulate_keystrokes("ctrl-shift-k");
    let id = capture_id(&shell, &mut cx);
    assert!(id > 0);
    shell.update(&mut cx, |s, _| s.focus_side = 1);
    let _ = sent();
    snap(&shell, &mut cx, id, &format!("{FILE},{FILE}"));
    assert!(!sent().iter().any(|l| l.contains(r#""op":"validate""#)));
    assert!(shell.read_with(&cx, |s, _| s.menu.captured.is_none()));
    shell.update(&mut cx, |s, _| s.stop_for_app_quit());
}

#[gpui::test]
fn bound_dropbox_and_sharelink_wait_for_snapshot_and_provider_probe(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    seed_builtin_plugins(&shell, &mut cx);
    land(&shell, &mut cx, "/files", home(), 1);
    set_cursor(&shell, &mut cx, 2);
    bind(
        &shell,
        &mut cx,
        "[[ctrlshift]]\nkey = \"D\"\naction = \"dropbox\"\n\
         [[ctrlshift]]\nkey = \"L\"\naction = \"sharelink\"\n",
    );
    let formats_json = |id: u64| {
        format!(
            r#"{{"t":"formats","id":{id},"archive":[],"providers":{{"dropbox":{{"installed":true,"command":"/fixture/dropbox"}},"dropboxInfo":"{{\"personal\":{{\"path\":\"/Dropbox\"}}}}"}}}}"#
        )
    };

    // 1. Bound dropbox on file outside /Dropbox.
    let _ = sent();
    cx.simulate_keystrokes("ctrl-shift-d");
    let id = capture_id(&shell, &mut cx);
    assert!(id > 0);
    snap(&shell, &mut cx, id, &FILE.to_string());
    assert!(!sent().iter().any(|l| l.contains(r#""op":"validate""#)));
    deliver(&shell, &mut cx, &formats_json(id));
    assert!(sent()
        .iter()
        .any(|l| l.contains(r#""op":"providerDestination""#)));
    deliver(
        &shell,
        &mut cx,
        &format!(r#"{{"t":"menuaction","id":{id},"op":"providerDestination","ok":true}}"#),
    );
    assert!(sent().iter().any(|l| l.contains(r#""c":"formats""#)));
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
        "expected dropbox validate after probe: {validated:?}"
    );
    shell.update_in(&mut cx, |s, window, cx| s.retire_menu(window, cx));

    // 2. Bound sharelink on file inside /Dropbox.
    shell.update_in(&mut cx, |s, window, cx| {
        let _ = s.step(
            0,
            crate::window::navigate::Step::Open("/Dropbox".into()),
            window,
            cx,
        );
    });
    land(
        &shell,
        &mut cx,
        "/Dropbox",
        vec![entry("notes.txt", FILE)],
        2,
    );
    set_cursor(&shell, &mut cx, 0);
    let _ = sent();
    cx.simulate_keystrokes("ctrl-shift-l");
    let id = capture_id(&shell, &mut cx);
    assert!(id > 0);
    snap(&shell, &mut cx, id, &FILE.to_string());
    deliver(&shell, &mut cx, &formats_json(id));
    deliver(
        &shell,
        &mut cx,
        &format!(r#"{{"t":"menuaction","id":{id},"op":"providerDestination","ok":true}}"#),
    );
    deliver(&shell, &mut cx, &formats_json(id));
    shell.update_in(&mut cx, |s, window, cx| {
        for gen_id in 1..=6 {
            s.plugin_fixture_dropbox(gen_id, "Up to date");
        }
        s.provider_refresh(window, cx);
    });
    let validated = sent();
    assert!(
        validated
            .iter()
            .any(|l| l.contains(r#""op":"validate""#) && l.contains(r#""action":"sharelink""#)),
        "expected sharelink validate after probe: {validated:?}"
    );
    shell.update(&mut cx, |s, _| s.stop_for_app_quit());
}
