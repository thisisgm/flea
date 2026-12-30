//! The panel is reused across openings. Its search editor still needs a fresh input session.
use crate::{backend::Backend, state::tests::shell_with};
use flea::jsondoc::Json;
use gpui::{Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point, TestAppContext};

fn click(cx: &mut gpui::VisualTestContext, at: Point<Pixels>) {
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::none(),
        click_count: 1,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::none(),
        click_count: 1,
    });
    draw(cx);
}

fn draw(cx: &mut gpui::VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
}

fn saved_tag(data: &Json, slot: &str) -> Option<String> {
    data.get("tagNames")
        .and_then(|map| map.get(slot))
        .and_then(Json::as_str)
        .map(str::to_owned)
}

fn open_places_tag_row(
    shell: &gpui::Entity<crate::state::Shell>,
    cx: &mut gpui::VisualTestContext,
    row_id: &str,
) -> Point<Pixels> {
    shell.update_in(cx, |shell, window, cx| {
        shell.open_settings(window, cx);
        let panel = shell.settings.panel.clone().unwrap();
        panel.update(cx, |view, cx| {
            view.panel.show_section("places");
            let row = view
                .panel
                .rows
                .iter()
                .position(|row| row.id == row_id)
                .expect("tag row present");
            view.panel.cursor = row;
            view.panel.reveal();
            cx.notify();
        });
    });
    draw(cx);
    let bounds = shell.read_with(cx, |shell, cx| {
        shell
            .settings
            .panel
            .as_ref()
            .unwrap()
            .read(cx)
            .probe
            .bounds(&format!("row:{row_id}"))
            .expect("tag row painted")
    });
    gpui::point(bounds.left() + gpui::px(40.), bounds.center().y)
}

#[gpui::test]
fn settings_search_accepts_input_after_closing_and_reopening(cx: &mut TestAppContext) {
    let (backend, _requests) = Backend::test_channel();
    let (shell, mut cx) = cx.add_window_view(|_, cx| shell_with(backend, cx));
    for term in ["view", "size"] {
        shell.update_in(&mut cx, |shell, window, cx| shell.open_settings(window, cx));
        cx.simulate_keystrokes("/");
        cx.simulate_input(term);
        shell.read_with(&cx, |shell, cx| {
            let view = shell.settings.panel.as_ref().unwrap().read(cx);
            assert_eq!(view.panel.query.as_deref(), Some(term));
        });
        cx.simulate_keystrokes("escape escape");
        assert!(!shell.read_with(&cx, |shell, _| shell.settings.opened));
    }
}

#[gpui::test]
fn closing_settings_mid_tag_draft_settles_so_reopen_never_overwrites_sidebar_rename(
    cx: &mut TestAppContext,
) {
    let (backend, _requests) = Backend::test_channel();
    let (shell, mut cx) = cx.add_window_view(|_, cx| shell_with(backend, cx));

    // 1. Close via header X button while editing Red.
    let red_at = open_places_tag_row(&shell, &mut cx, "tagNames.red");
    click(&mut cx, red_at);
    cx.simulate_input("Old");
    draw(&mut cx);
    let close_at = shell.read_with(&cx, |shell, cx| {
        shell
            .settings
            .panel
            .as_ref()
            .unwrap()
            .read(cx)
            .probe
            .bounds("close")
            .expect("close button painted")
            .center()
    });
    click(&mut cx, close_at);
    shell.read_with(&cx, |shell, cx| {
        assert!(!shell.settings.opened);
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        assert!(!view.panel.editing_tag(), "close must settle tag_edit");
        assert_eq!(
            saved_tag(&shell.launch.settings.data, "red").as_deref(),
            Some("Old"),
            "close must commit active tag draft immediately"
        );
    });
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.rename_tag(0, "Red", "Newer", window, cx);
    });
    draw(&mut cx);
    assert_eq!(
        shell.read_with(&cx, |shell, _| saved_tag(
            &shell.launch.settings.data,
            "red"
        )),
        Some("Newer".into())
    );
    shell.update_in(&mut cx, |shell, window, cx| shell.open_settings(window, cx));
    draw(&mut cx);
    shell.read_with(&cx, |shell, cx| {
        assert_eq!(
            saved_tag(&shell.launch.settings.data, "red").as_deref(),
            Some("Newer"),
            "reopening Settings must not overwrite sidebar rename with stale draft"
        );
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        assert_eq!(
            saved_tag(view.panel.document(), "red").as_deref(),
            Some("Newer")
        );
    });

    // 2. Close via ground click outside the card while editing Orange.
    let orange_at = open_places_tag_row(&shell, &mut cx, "tagNames.orange");
    click(&mut cx, orange_at);
    cx.simulate_input("GroundOld");
    draw(&mut cx);
    click(&mut cx, gpui::point(gpui::px(2.), gpui::px(2.)));
    shell.read_with(&cx, |shell, cx| {
        assert!(!shell.settings.opened);
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        assert!(!view.panel.editing_tag());
        assert_eq!(
            saved_tag(&shell.launch.settings.data, "orange").as_deref(),
            Some("GroundOld")
        );
    });
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.rename_tag(0, "Orange", "GroundNewer", window, cx);
    });
    shell.update_in(&mut cx, |shell, window, cx| shell.open_settings(window, cx));
    draw(&mut cx);
    assert_eq!(
        shell.read_with(&cx, |shell, _| saved_tag(
            &shell.launch.settings.data,
            "orange"
        )),
        Some("GroundNewer".into())
    );

    // 3. Close via host open_sheet while editing Yellow.
    let yellow_at = open_places_tag_row(&shell, &mut cx, "tagNames.yellow");
    click(&mut cx, yellow_at);
    cx.simulate_input("SheetOld");
    draw(&mut cx);
    shell.update_in(&mut cx, |shell, window, cx| shell.open_sheet(window, cx));
    draw(&mut cx);
    shell.read_with(&cx, |shell, cx| {
        assert!(!shell.settings.opened);
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        assert!(!view.panel.editing_tag());
        assert_eq!(
            saved_tag(&shell.launch.settings.data, "yellow").as_deref(),
            Some("SheetOld")
        );
    });
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.rename_tag(0, "Yellow", "SheetNewer", window, cx);
    });
    shell.update_in(&mut cx, |shell, window, cx| shell.open_settings(window, cx));
    draw(&mut cx);
    assert_eq!(
        shell.read_with(&cx, |shell, _| saved_tag(
            &shell.launch.settings.data,
            "yellow"
        )),
        Some("SheetNewer".into())
    );
}
