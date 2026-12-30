//! EY-550: a shelf plugin someone added gets Add to Shelf while the built-in Shelf is off, and the files reach it.
use super::*;
use flea::ui_logic_plugin_settings::wire;

const MANIFEST: &str = r#"{"schemaVersion":1,"id":"example.pile","name":"Pile","version":"1.0.0","author":"Me","license":"MIT",
"description":"Switches a bar pile.","kinds":["shelf"],"entryPoints":{"run":"run"},
"shelf":{"omarchyPlugin":"pile"},"access":[]}"#;

// Answers hello, then writes each request beside it and answers done.
const RUN: &str = "#!/bin/sh\nread hello\nprintf '%s\\n' '{\"op\":\"ready\"}'\nwhile IFS= read -r line; do printf '%s\\n' \"$line\" >> requests.jsonl; printf '%s\\n' '{\"op\":\"done\"}'; done\n";

// As RUN, but it answers hello only once the test has put `go` beside it.
const HELD: &str = "#!/bin/sh\nread hello\nuntil [ -e go ]; do sleep 0.01; done\nprintf '%s\\n' '{\"op\":\"ready\"}'\nwhile IFS= read -r line; do printf '%s\\n' \"$line\" >> requests.jsonl; printf '%s\\n' '{\"op\":\"done\"}'; done\n";

// Counts each start in the plugin's folder, then exits before hello.
const CRASH: &str = "#!/bin/sh\necho start >> starts\nexit 4\n";

fn pile(root: &Path, run: &str) -> (Plugin, PathBuf) {
    assert!(root.is_absolute() && root.join(".flea-test-sandbox").is_file());
    let folder = root.join("config/flea/plugins/example.pile");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("manifest.json"), MANIFEST).unwrap();
    flea::executable_file::write(&folder.join("run"), run.as_bytes(), 0o755).unwrap();
    std::fs::create_dir_all(root.join("state/flea")).unwrap();
    std::fs::write(
        root.join("state/flea/ui.json"),
        r#"{"plugins":{"example.pile":{"enabled":true}},"shelf":{"enabled":false}}"#,
    )
    .unwrap();
    let plugin = Plugin {
        manifest: manifest::parse(MANIFEST, false).unwrap(),
        source: Source::Folder(folder.to_string_lossy().into()),
        enabled: true,
        failure: None,
        identity: String::new(),
        mark_path: String::new(),
        settings: Vec::new(),
        shelf: None,
    };
    (plugin, folder)
}

// The real plugin host over the scratch homes, with the built-in Shelf off, once it lists the added pile.
fn real_host(cx: &mut TestAppContext, fixture: &mut Fixture, root: &Path) {
    let mut command = Command::new(backend::binary());
    command
        .arg("--plugin-host")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", root.join("home"))
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("XDG_DATA_HOME", root.join("data"))
        .env("XDG_CACHE_HOME", root.join("cache"))
        .env("XDG_STATE_HOME", root.join("state"))
        .current_dir(root);
    let backend =
        Backend::start_with(command, wire::request_line(0, "list", "", Vec::new())).unwrap();
    let _ = backend.test_own(cx);
    fixture.drained = Some(backend.drained());
    update(cx, fixture.handle, |shell, window, cx| {
        shell.launch.settings.data = flea::uistate::from_file(r#"{"shelf":{"enabled":false}}"#);
        shell.follow_plugins(window, cx);
        shell
            .plugins
            .host
            .as_ref()
            .unwrap()
            .clone()
            .update(cx, |host, cx| host.test_attach(backend, cx));
    });
    fixture.real_host = true;
    wait(cx, |cx| {
        update(cx, fixture.handle, |shell, _, cx| {
            let host = shell.plugins.host.as_ref().unwrap().read(cx);
            host.plugins
                .iter()
                .any(|p| p.manifest.id == "example.pile" && p.enabled && p.failure.is_none())
        })
    });
}

#[gpui::test]
fn add_to_shelf_reaches_an_added_shelf_plugin_while_the_builtin_is_off(cx: &mut TestAppContext) {
    cx.scheduler().allow_parking();
    let root = scratch();
    let (plugin, folder) = pile(&root, RUN);
    let mut fixture = open(cx, root.clone(), plugin);
    real_host(cx, &mut fixture, &root);
    fixture.menu(cx, 0, vec![]);
    // Opening a file's menu readies the added shelf, and its Add to Shelf row joins the open menu.
    wait(cx, |cx| {
        fixture.entries(cx).iter().any(|entry| entry.id == "shelf")
    });
    let validate = fixture.choose(cx, "addToShelf", "").unwrap();
    fixture.validated(cx, &validate, &[root.join("notes.txt")]);
    wait(cx, |cx| {
        !receipt(&folder, "shelf").is_empty()
            && update(cx, fixture.handle, |shell, _, _| {
                shell.panes[0].as_ref().unwrap().status.as_str() == "Added it to the shelf"
            })
    });
    let requests = receipt(&folder, "shelf");
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert_eq!(
        requests[0].get("action").and_then(Json::as_str),
        Some("add")
    );
    assert_eq!(
        requests[0]
            .get("paths")
            .and_then(Json::as_array)
            .map(|paths| paths.iter().filter_map(Json::as_str).collect::<Vec<_>>()),
        Some(vec![root.join("notes.txt").to_str().unwrap()])
    );
    stop(cx, &fixture);
}

#[gpui::test]
fn add_to_shelf_follows_the_builtin_switch_even_when_the_listing_says_on(cx: &mut TestAppContext) {
    let root = scratch();
    let (plugin, _) = pile(&root, RUN);
    let fixture = open(cx, root, plugin);
    let (manifest, _) = flea::ui_logic_plugin_settings::builtin::manifests()
        .into_iter()
        .find(|(m, _)| m.id == "flea.shelf")
        .unwrap();
    update(cx, fixture.handle, |shell, _, _| {
        // Only the built-in Shelf, listed as on and healthy, so shelf.enabled alone decides the row.
        shell.menu.plugin_runtime.plugins = vec![Plugin {
            manifest,
            source: Source::Builtin,
            enabled: true,
            failure: None,
            identity: String::new(),
            mark_path: String::new(),
            settings: Vec::new(),
            shelf: None,
        }];
        shell.launch.settings.data = flea::uistate::from_file(r#"{"shelf":{"enabled":false}}"#);
        assert!(shell.menu_hidden().contains(&"shelf".to_owned()));
        shell.launch.settings.data = flea::uistate::from_file(r#"{"shelf":{"enabled":true}}"#);
        assert!(!shell.menu_hidden().contains(&"shelf".to_owned()));
        shell.menu.plugin_runtime.plugins.clear();
        assert!(shell.menu_hidden().contains(&"shelf".to_owned()));
    });
}

#[gpui::test]
fn a_shelf_plugin_that_cannot_start_is_started_once_across_menu_opens(cx: &mut TestAppContext) {
    cx.scheduler().allow_parking();
    let root = scratch();
    let (plugin, folder) = pile(&root, CRASH);
    let mut fixture = open(cx, root.clone(), plugin);
    real_host(cx, &mut fixture, &root);
    let handle = fixture.handle;
    let failed = |cx: &mut TestAppContext| {
        update(cx, handle, |shell, _, cx| {
            let host = shell.plugins.host.as_ref().unwrap().read(cx);
            host.plugins
                .iter()
                .any(|p| p.manifest.id == "example.pile" && p.failure.is_some())
        })
    };
    for _ in 0..3 {
        fixture.menu(cx, 0, vec![]);
        wait(cx, &failed);
        assert!(!fixture.entries(cx).iter().any(|entry| entry.id == "shelf"));
        update(cx, fixture.handle, |shell, window, cx| {
            shell.retire_menu(window, cx)
        });
    }
    // The failed listing keeps prepare and the backend from starting it again, with no restart budget in the session.
    let deadline = Instant::now() + Duration::from_millis(500);
    while Instant::now() < deadline {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        std::fs::read_to_string(folder.join("starts"))
            .unwrap()
            .lines()
            .count(),
        1
    );
    stop(cx, &fixture);
}

#[gpui::test]
fn bound_add_to_shelf_reaches_added_shelf_plugin_before_any_menu(cx: &mut TestAppContext) {
    cx.scheduler().allow_parking();
    let root = scratch();
    let (plugin, folder) = pile(&root, HELD);
    let mut fixture = open(cx, root.clone(), plugin);
    real_host(cx, &mut fixture, &root);
    update(cx, fixture.handle, |shell, window, cx| {
        // Fresh window: clear pre-seeded menu runtime plugins so no prior menu ever populated them.
        shell.menu.plugin_runtime.plugins.clear();
        shell.panes[0].as_mut().unwrap().pane.cursor = 0;
        crate::window::user_keys::test_fixture::seed(shell, cx);
        shell.user_keys.facts.keys =
            flea::keys::user::parse("[[ctrlshift]]\nkey = \"S\"\naction = \"addToShelf\"\n");
        shell.user_keys_changed(window, cx);
        window.focus(&shell.focus, cx);
        let host = shell.plugins.host.as_ref().unwrap().read(cx);
        let pile = host
            .plugins
            .iter()
            .find(|p| p.manifest.id == "example.pile")
            .unwrap();
        assert!(pile.enabled && pile.failure.is_none());
        assert!(
            !host.healthy(pile),
            "added shelf plugin must not be ready before any menu opens"
        );
        assert!(shell.declared_menu_plugins("shelf").next().is_none());
    });
    let _ = fixture.drain();

    {
        let mut vcx = gpui::VisualTestContext::from_window(fixture.handle.into(), cx);
        vcx.simulate_keystrokes("ctrl-shift-s");
    }

    let snapshot = fixture
        .drain()
        .into_iter()
        .find(|r| r.get("op").and_then(Json::as_str) == Some("snapshot"))
        .expect("bound addToShelf must send snapshot on the first press before any menu opens");
    let id = snapshot.get("id").unwrap().clone();
    fixture.feed(
        cx,
        Json::Obj(vec![
            ("t".into(), Json::Str("menuaction".into())),
            ("op".into(), Json::Str("snapshot".into())),
            ("id".into(), id),
            ("ok".into(), Json::Bool(true)),
            ("kinds".into(), Json::Arr(vec![])),
        ]),
    );
    let validate = fixture
        .drain()
        .into_iter()
        .find(|r| {
            r.get("op").and_then(Json::as_str) == Some("validate")
                && r.get("action").and_then(Json::as_str) == Some("addToShelf")
        })
        .expect("bound addToShelf must validate after snapshot");
    // Prove the added plugin is still not in host.ready when plugin_shelve dispatches.
    let still_unready = update(cx, fixture.handle, |shell, _, cx| {
        let host = shell.plugins.host.as_ref().unwrap().read(cx);
        let pile = host
            .plugins
            .iter()
            .find(|p| p.manifest.id == "example.pile")
            .unwrap();
        pile.enabled && pile.failure.is_none() && !host.healthy(pile)
    });
    assert!(
        still_unready,
        "added shelf plugin must still be unready at shelve dispatch"
    );
    fixture.validated(cx, &validate, &[root.join("notes.txt")]);
    std::fs::write(folder.join("go"), "").unwrap();

    wait(cx, |cx| {
        !receipt(&folder, "shelf").is_empty()
            && update(cx, fixture.handle, |shell, _, _| {
                shell.panes[0].as_ref().unwrap().status.as_str() == "Added it to the shelf"
            })
    });
    let requests = receipt(&folder, "shelf");
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert_eq!(
        requests[0].get("action").and_then(Json::as_str),
        Some("add")
    );
    assert_eq!(
        requests[0]
            .get("paths")
            .and_then(Json::as_array)
            .map(|paths| paths.iter().filter_map(Json::as_str).collect::<Vec<_>>()),
        Some(vec![root.join("notes.txt").to_str().unwrap()])
    );
    stop(cx, &fixture);
}

#[gpui::test]
fn bound_add_to_shelf_refuses_disabled_or_failed_added_shelf_plugin(cx: &mut TestAppContext) {
    let root = scratch();
    let (plugin, _) = pile(&root, RUN);
    let mut fixture = open(cx, root.clone(), plugin.clone());
    update(cx, fixture.handle, |shell, window, cx| {
        shell.launch.settings.data = flea::uistate::from_file(r#"{"shelf":{"enabled":false}}"#);
        shell.menu.plugin_runtime.plugins.clear();
        shell.panes[0].as_mut().unwrap().pane.cursor = 0;
        crate::window::user_keys::test_fixture::seed(shell, cx);
        shell.user_keys.facts.keys =
            flea::keys::user::parse("[[ctrlshift]]\nkey = \"S\"\naction = \"addToShelf\"\n");
        shell.user_keys_changed(window, cx);
        shell.follow_plugins(window, cx);
        window.focus(&shell.focus, cx);
    });
    let (unavailable, refused) = update(cx, fixture.handle, |shell, _, _| {
        (
            shell.locale.catalog.tr("menu.refusal.unavailable"),
            shell.locale.catalog.tr("menu.shelf.refused"),
        )
    });
    let note_path = root.join("notes.txt").to_string_lossy().into_owned();

    // 1. Disabled added shelf plugin is refused by both the key gate and plugin_shelve.
    let mut disabled = plugin.clone();
    disabled.enabled = false;
    update(cx, fixture.handle, |shell, _, cx| {
        shell
            .plugins
            .host
            .as_ref()
            .unwrap()
            .clone()
            .update(cx, |host, _| host.plugins = vec![disabled]);
    });
    let _ = fixture.drain();
    {
        let mut vcx = gpui::VisualTestContext::from_window(fixture.handle.into(), cx);
        vcx.simulate_keystrokes("ctrl-shift-s");
    }
    assert!(
        !fixture
            .drain()
            .iter()
            .any(|r| r.get("op").and_then(Json::as_str) == Some("snapshot")),
        "disabled added shelf plugin must not send snapshot"
    );
    update(cx, fixture.handle, |shell, window, cx| {
        assert!(shell.menu.captured.is_none());
        let notice = shell.status_messages(cx, |messages, _| messages.notice().to_owned());
        assert_eq!(notice, unavailable);
        shell.plugin_shelve(0, vec![note_path.clone()], window, cx);
        assert_eq!(shell.panes[0].as_ref().unwrap().status.as_str(), refused);
        shell.panes[0].as_mut().unwrap().status = gpui::SharedString::default();
    });

    // 2. Failed added shelf plugin is refused by both the key gate and plugin_shelve.
    let mut failed = plugin;
    failed.failure = Some(manifest::Invalid::new("crashed", "crashed on start"));
    update(cx, fixture.handle, |shell, _, cx| {
        shell
            .plugins
            .host
            .as_ref()
            .unwrap()
            .clone()
            .update(cx, |host, _| host.plugins = vec![failed]);
    });
    let _ = fixture.drain();
    {
        let mut vcx = gpui::VisualTestContext::from_window(fixture.handle.into(), cx);
        vcx.simulate_keystrokes("ctrl-shift-s");
    }
    assert!(
        !fixture
            .drain()
            .iter()
            .any(|r| r.get("op").and_then(Json::as_str) == Some("snapshot")),
        "failed added shelf plugin must not send snapshot"
    );
    update(cx, fixture.handle, |shell, window, cx| {
        assert!(shell.menu.captured.is_none());
        let notice = shell.status_messages(cx, |messages, _| messages.notice().to_owned());
        assert_eq!(notice, unavailable);
        shell.plugin_shelve(0, vec![note_path], window, cx);
        assert_eq!(shell.panes[0].as_ref().unwrap().status.as_str(), refused);
    });
}
