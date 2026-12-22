//! The frame's cached copy equals a fresh decode after every production writer of the settings document.
use super::RenderSettings;
use crate::{
    backend::Backend,
    g2::context_menus::join::Captured,
    list::{bench, columns::StoredWidths, pane::Held},
    navigation::{folder_state::Order, sort::apply_own_patch, Command},
    state::{tests::shell_with, Shell},
    window::startup::Settings,
};
use flea::jsondoc::{parse, Json};
use gpui::{px, size, AppContext as _, TestAppContext, WindowHandle};
use std::rc::Rc;

// Every field RenderSettings holds, each away from its default.
const CHANGES: [&str; 8] = [
    r#"{"columns":["name","mode","created","kind"]}"#,
    r#"{"columnWidths":{"size":211,"created":222}}"#,
    r#"{"showGitStatus":true}"#,
    r#"{"addressBar":"path"}"#,
    r#"{"density":"tight"}"#,
    r#"{"preview":{"thumbSize":"large"}}"#,
    r#"{"preview":{"thumbnails":"off"}}"#,
    r#"{"preview":{"list":true}}"#,
];

fn patched(data: &Json, patch: &str) -> Json {
    flea::uistate::patched(data, &parse(patch).unwrap()).unwrap()
}

fn current(settings: &Settings, writer: &str) -> RenderSettings {
    let cached = settings.cached_render();
    assert_eq!(
        cached,
        RenderSettings::read(&settings.data),
        "{writer} left the frame's copy stale"
    );
    cached
}

fn open(cx: &mut TestAppContext) -> WindowHandle<Shell> {
    let (backend, _requests) = Backend::test_channel();
    let handle = cx.open_window(size(px(1100.), px(700.)), |_, cx| {
        let mut shell = shell_with(backend, cx);
        shell.launch.settings = Settings::from_json(flea::uischema::defaults());
        let host = shell.panes[0].as_mut().unwrap();
        host.backend = None;
        let rows = bench::fixture("uniform");
        host.pane.held = Rc::new(Held {
            listing: 2,
            total: rows.len(),
            start: 0,
            rows,
        });
        host.list.borrow_mut().typeface = bench::bench_typeface();
        shell
    });
    cx.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    handle
}

#[test]
fn a_new_document_decodes_every_frame_preference() {
    let defaults = flea::uischema::defaults();
    let before = current(&Settings::from_json(defaults.clone()), "from_json");
    for change in CHANGES {
        let settings = Settings::from_json(patched(&defaults, change));
        assert_ne!(
            current(&settings, change),
            before,
            "{change} changes nothing a frame reads"
        );
    }
}

#[test]
fn a_width_refresh_replaces_only_the_stale_widths() {
    let mut settings = Settings::from_json(flea::uischema::defaults());
    let before = settings.cached_render();
    settings.data = patched(&settings.data, CHANGES[1]);
    assert_ne!(
        settings.cached_render(),
        RenderSettings::read(&settings.data),
        "the fixture must start stale"
    );
    settings.refresh_render_widths();
    let after = current(&settings, "refresh_render_widths");
    assert_eq!(after.widths, StoredWidths::from_settings(&settings.data));
    assert_eq!(
        RenderSettings {
            widths: before.widths,
            ..after
        },
        before
    );
}

#[gpui::test]
fn every_window_writer_keeps_the_copy_current(cx: &mut TestAppContext) {
    let handle = open(cx);
    for change in CHANGES {
        handle
            .update(cx, |shell, window, cx| {
                shell.change_settings(parse(change).unwrap(), window, cx);
                current(&shell.launch.settings, change);
            })
            .unwrap();
    }
    cx.update_window(handle.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    })
    .unwrap();
    let order = |key| Order { key, desc: true };
    handle
        .update(cx, |shell, window, cx| {
            let before = shell.launch.settings.cached_render();
            shell.fit_list_columns(window, cx);
            let fitted = current(&shell.launch.settings, "fit_list_columns");
            assert_ne!(fitted.widths, before.widths, "autofit stored no width");

            // Per-folder memory owns the order while it is on, so the global writer needs it off.
            shell.change_settings(parse(r#"{"rememberSort":false}"#).unwrap(), window, cx);
            let data = shell.launch.settings.data.clone();
            shell.remember_global_sort(0, order("size"));
            assert_ne!(shell.launch.settings.data, data, "no global sort stored");
            current(&shell.launch.settings, "remember_global_sort");

            let data = shell.launch.settings.data.clone();
            let folder = Captured {
                side: 0,
                listing: 2,
                rows: Vec::new(),
                cursor: 0,
                path: "/neighbour".into(),
                identity: String::new(),
                id: 0,
                ready: true,
                kinds: Vec::new(),
                background: true,
                target: None,
            };
            assert!(shell.neighbour_sort(&folder, "kind", window, cx));
            assert_ne!(shell.launch.settings.data, data, "no neighbour sort stored");
            current(&shell.launch.settings, "neighbour_sort");

            let data = shell.launch.settings.data.clone();
            let own = r#"{"folderSorts":{"/files":{"key":"date","reverse":true}}}"#;
            apply_own_patch(
                &mut shell.launch.settings.data,
                &Command::Persist(own.into()),
            );
            assert_ne!(shell.launch.settings.data, data, "no folder sort stored");
            current(&shell.launch.settings, "apply_own_patch");
        })
        .unwrap();
}
