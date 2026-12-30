//! Shell-level parity checks: Recent never pins to favourites, and Settings search mounts the plugin pane and surfaces its rows.
use super::store::Worker;
use crate::backend::Backend;
use flea::ui_logic_plugin_settings::{manifest, schema, wire};
use flea::ui_logic_settings_pages::pages::SECTIONS;
use gpui::TestAppContext;

const GREETER: &str = r#"{"schemaVersion":1,"id":"mtorvik.greeter","name":"Greeter","version":"0.1.0","author":"mtorvik","license":"MIT","description":"Greets the folder you are in.","kinds":["menu-action"],"entryPoints":{"run":"bin/flea-greeter"},"menuActions":[{"id":"greet","label":"Greet","glyph":"hash","when":{"minItems":1}}],"access":["selection"],"schema":[{"key":"greeting","type":"string","label":"Greeting","placeholder":"Hello","defaultValue":"Hi"}]}"#;

fn plugin_listing() -> String {
    let manifest = manifest::parse(GREETER, false).unwrap();
    let settings = schema::settings(&manifest.schema, None);
    let plugin = wire::Plugin {
        manifest,
        source: wire::Source::Git("https://github.com/mtorvik/flea-greeter".into()),
        enabled: true,
        failure: None,
        identity: String::new(),
        mark_path: String::new(),
        settings,
        shelf: None,
    };
    wire::listing_line(&wire::Listing {
        id: 1,
        plugins: vec![plugin],
    })
}

#[gpui::test]
fn recent_is_never_pinned_to_favourites(cx: &mut TestAppContext) {
    let (backend, _requests) = Backend::test_channel();
    let (writes, queued) = std::sync::mpsc::channel();
    let (_updates, updates) = async_channel::unbounded();
    let (shell, mut cx) = cx.add_window_view(|window, cx| {
        let mut shell = crate::state::tests::shell_with(backend, cx);
        shell.launch.settings.data = flea::uischema::defaults();
        shell.settings.worker = Some(Worker { writes, updates });
        window.focus(&shell.focus, cx);
        shell
    });
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.panes[0].as_mut().unwrap().path = "flea:recent".into();
            shell.settings_host_action("addFavourite", window, cx);
            assert!(shell.settings.favourite_writes.is_empty());
            assert!(
                queued.try_recv().is_err(),
                "Recent queues no favourite write"
            );
            shell.panes[0].as_mut().unwrap().path = "/files".into();
            shell.settings_host_action("addFavourite", window, cx);
            assert_eq!(shell.settings.favourite_writes.len(), 1, "a folder pins");
            assert!(queued.try_recv().is_ok(), "a folder queues its write");
        });
    });
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn settings_search_mounts_the_plugins_pane_and_surfaces_its_rows(cx: &mut TestAppContext) {
    let (backend, _requests) = Backend::test_channel();
    let (shell, mut cx) = cx.add_window_view(|_, cx| {
        let mut shell = crate::state::tests::shell_with(backend, cx);
        shell.launch.settings.data = flea::uischema::defaults();
        shell
    });
    shell.update_in(&mut cx, |shell, window, cx| shell.open_settings(window, cx));
    cx.simulate_keystrokes("/ g r e e t i n g");
    cx.run_until_parked();
    shell.read_with(&cx, |shell, cx| {
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        assert_eq!(view.panel.query.as_deref(), Some("greeting"));
        assert!(!shell.settings.plugins.shown, "Plugins was never shown");
        assert!(
            shell.settings.plugins.pane.is_some(),
            "a standing search mounts the plugin pane"
        );
        assert!(
            shell.settings.plugins.flushed.iter().any(|line| {
                flea::jsondoc::parse(line).ok().is_some_and(|doc| {
                    doc.get("c").and_then(flea::jsondoc::Json::as_str) == Some("plugins")
                        && doc.get("op").and_then(flea::jsondoc::Json::as_str) == Some("list")
                })
            }),
            "mounting Plugins for search must flush a list request: {:?}",
            shell.settings.plugins.flushed
        );
    });
    cx.update(|_, cx| {
        shell.update(cx, |shell, cx| {
            shell.settings_plugins_reply(&plugin_listing(), cx)
        });
    });
    cx.update(|window, cx| window.draw(cx));
    cx.run_until_parked();
    shell.read_with(&cx, |shell, cx| {
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        let panel = &view.panel;
        let rows = &panel.facts.plugin_rows;
        assert!(
            rows.iter()
                .any(|row| row.label.resolve(&panel.catalog) == "Greeting"),
            "{rows:?}"
        );
        let mut labels = Vec::new();
        for group in &panel.results {
            assert_eq!(SECTIONS[group.section].id, "plugins");
            let rows = panel.everything_rows(group.section);
            for hit in &group.hits {
                labels.push(rows[hit.row].label.resolve(&panel.catalog));
            }
        }
        assert_eq!(panel.results.len(), 1, "one plugin hit group: {labels:?}");
        assert!(
            labels.iter().any(|label| label == "Greeting"),
            "the plugin setting is a search hit: {labels:?}"
        );
    });
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
