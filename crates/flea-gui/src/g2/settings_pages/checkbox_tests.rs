//! Inspect the same AccessKit updates GPUI submits to the native adapter.
use super::{claim::Claim, geometry_tests::settings_in, SettingsView};
use flea::jsondoc::{self, Json};
use gpui::{
    AnyWindowHandle, App, AppContext, Entity, MouseButton, MouseDownEvent, MouseUpEvent,
    PlatformInput, Window, WindowOptions,
};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

fn check(window: &mut Window, cx: &mut App, label: &str, value: &str, enabled: bool, active: bool) {
    window.refresh();
    window.draw(cx).clear(cx);
    let tree = jsondoc::parse(&window.debug_a11y_tree_json().unwrap()).unwrap();
    let nodes = tree.get("nodes").and_then(Json::as_object).unwrap();
    let mut matches = nodes.iter().filter_map(|(id, node)| {
        let aria = node.get("aria")?;
        (aria.get("label")?.as_str()? == label).then_some((id, aria))
    });
    let (id, aria) = matches.next().unwrap_or_else(|| panic!("missing {label}"));
    assert!(matches.next().is_none(), "duplicate control for {label}");
    assert_eq!(aria.get("role").and_then(Json::as_str), Some("CheckBox"));
    assert_eq!(
        aria.get("toggled").and_then(Json::as_str),
        Some(value),
        "{label}"
    );
    let actions = aria
        .get("on_action")
        .and_then(Json::as_array)
        .unwrap_or_default();
    let has = |name| actions.iter().any(|a| a.as_str() == Some(name));
    assert_eq!(has("Click"), enabled);
    assert!(!has("Focus"));
    let descendant = tree.get("active_descendant_focus").and_then(Json::as_str);
    assert_eq!(descendant, active.then_some(id.as_str()), "{label}");
}

// GPUI dispatches AccessKit Click as a press and release at the node's center.
fn click(view: &Entity<SettingsView>, id: &str, window: &mut Window, cx: &mut App) {
    let position = view
        .read(cx)
        .probe
        .bounds(&format!("row:{id}"))
        .unwrap()
        .center();
    window.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
            position,
            button: MouseButton::Left,
            modifiers: Default::default(),
            click_count: 1,
            first_mouse: false,
        }),
        cx,
    );
    window.dispatch_event(
        PlatformInput::MouseUp(MouseUpEvent {
            position,
            button: MouseButton::Left,
            modifiers: Default::default(),
            click_count: 1,
        }),
        cx,
    );
}

fn exercise(view: &Entity<SettingsView>, window: &mut Window, cx: &mut App) {
    let catalog = view.read(cx).panel.catalog.clone();
    let remember = catalog.tr("settings.row.remember_view");
    let group = catalog.tr("settings.menus.group_basic");
    let default = catalog.tr("settings.default.label");
    view.update(cx, |view, cx| {
        view.panel.key("down", "", false);
        view.flush(cx);
    });
    check(window, cx, &remember, "False", true, true);
    click(view, "rememberViewPerFolder", window, cx);
    check(window, cx, &remember, "True", true, true);

    view.update(cx, |view, cx| {
        view.panel.key("/", "/", false);
        view.flush(cx);
    });
    check(window, cx, &remember, "True", true, false);
    view.update(cx, |view, cx| {
        view.panel.query_changed(remember.clone());
        view.flush(cx);
    });
    check(window, cx, &remember, "True", true, false);
    click(view, "rememberViewPerFolder", window, cx);
    check(window, cx, &remember, "False", true, false);
    assert_eq!(view.read(cx).panel.query.as_ref(), Some(&remember));

    view.update(cx, |view, cx| {
        view.panel.key("escape", "", false);
        view.panel.show_section("menus");
        view.flush(cx);
    });
    check(window, cx, &group, "True", true, true);
    click(view, "basic", window, cx);
    check(window, cx, &group, "False", true, true);
    click(view, "cut", window, cx);
    check(
        window,
        cx,
        &catalog.tr("settings.menus.cut"),
        "True",
        true,
        true,
    );
    view.update(cx, |view, cx| {
        view.panel.key("up", "", false);
        view.flush(cx);
    });
    check(window, cx, &group, "Mixed", true, true);
    click(view, "basic", window, cx);
    check(window, cx, &group, "True", true, true);

    view.update(cx, |view, cx| {
        view.panel.make_default = Claim::default().rows();
        view.panel.show_section("about");
        view.panel.cursor = view
            .panel
            .rows
            .iter()
            .position(|row| row.id == "makeDefault")
            .unwrap();
        view.panel.reveal();
        view.flush(cx);
    });
    check(window, cx, &default, "False", false, false);
    click(view, "makeDefault", window, cx);
    check(window, cx, &default, "False", false, false);

    let modified_time = catalog.tr("settings.row.picker_modified_time");
    view.update(cx, |view, cx| {
        view.panel.show_section("columns");
        view.panel.cursor = view
            .panel
            .rows
            .iter()
            .position(|row| row.id == "pickerModifiedTime")
            .unwrap();
        view.panel.reveal();
        view.flush(cx);
    });
    check(window, cx, &modified_time, "False", true, true);
    click(view, "pickerModifiedTime", window, cx);
    check(window, cx, &modified_time, "True", true, true);
    assert_eq!(
        view.read(cx).panel.document().get("pickerModifiedTime"),
        Some(&Json::Bool(true))
    );

    use crate::g2::plugin_settings::{page::Key, view::PluginsPane};
    let plugin = cx.new(PluginsPane::with_test_plugin);
    view.update(cx, |view, cx| {
        view.panel.show_section("plugins");
        view.plugins = Some(plugin.clone());
        view.flush(cx);
    });
    plugin.update(cx, |pane, cx| pane.key(Key::Down, cx));
    check(window, cx, "Checksums", "True", true, true);
    plugin.update(cx, |pane, cx| pane.key(Key::Enter, cx));
    check(window, cx, "Checksums", "True", true, true);
    plugin.update(cx, |pane, cx| {
        pane.key(Key::Down, cx);
        pane.key(Key::Down, cx);
    });
    check(
        window,
        cx,
        "Copy the sum to the clipboard",
        "True",
        true,
        true,
    );
}

#[test]
#[ignore = "requires a native window and an enabled private AT-SPI session"]
fn native_settings_checkboxes_follow_the_row_and_leave_search_in_control() {
    let completed = Rc::new(Cell::new(false));
    let observed = completed.clone();
    gpui_platform::application().run(move |cx| {
        let opening = cx.open_window(WindowOptions::default(), |window, cx| {
            cx.new(|cx| {
                let view = SettingsView::new(settings_in("de"), cx);
                window.focus(&view.focus, cx);
                view
            })
        });
        cx.spawn(async move |cx| {
            let window = opening.await.unwrap();
            let view = window.root(cx).unwrap();
            let window = AnyWindowHandle::from(window);
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                let ready = window
                    .update(cx, |_, window, cx| {
                        window.refresh();
                        window.draw(cx).clear(cx);
                        if !window.is_a11y_active() {
                            return false;
                        }
                        exercise(&view, window, cx);
                        true
                    })
                    .unwrap();
                if ready {
                    observed.set(true);
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(10))
                    .await;
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    assert!(completed.get(), "AT-SPI did not activate AccessKit");
}
