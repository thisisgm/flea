//! A Favorites menu removal goes through the locked settings operation writer.
use crate::window::dispatch::pb_places_tests::menu_fixture;
use gpui::TestAppContext;

#[gpui::test]
fn fxuish2b_settings_favourite_keeps_the_panel_and_keyboard(cx: &mut TestAppContext) {
    let (shell, mut cx) = menu_fixture(cx, true);
    let (backend, mut lines) = crate::backend::Backend::test_lines();
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.panes[0].as_mut().unwrap().backend = Some(backend);
            shell.retire_menu(window, cx);
            shell.open_settings(window, cx);
            shell
                .settings
                .panel
                .as_ref()
                .unwrap()
                .update(cx, |view, cx| {
                    view.panel.show_section("places");
                    view.panel.cursor = 1;
                    cx.notify();
                });
        })
    });
    cx.run_until_parked();
    let _ = std::iter::from_fn(&mut lines).collect::<Vec<_>>();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(shell.read_with(&cx, |shell, _| shell.settings.opened));
    assert!(cx.update(|window, cx| shell.read_with(cx, |shell, cx| {
        shell
            .settings
            .panel
            .as_ref()
            .unwrap()
            .read(cx)
            .focus
            .is_focused(window)
    })));
    assert!(std::iter::from_fn(&mut lines).any(|line| {
        flea::json::field_str(&line, "c").as_deref() == Some("list")
            && flea::json::field_str(&line, "path").as_deref() == Some("/target")
    }));
    cx.simulate_keystrokes("k");
    assert_eq!(
        crate::window::u07_tests::read(&shell, &mut cx, "settingsCursor", &[]),
        "0"
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn uish_misc_rename_reader_reports_the_backend_loss_state(cx: &mut TestAppContext) {
    let (shell, mut cx) = menu_fixture(cx, true);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.receive(
                0,
                crate::backend::Event::Failed(crate::backend::Failure {
                    key: "backend.closed",
                    detail: "closed reply stream".into(),
                }),
                window,
                cx,
            );
        })
    });
    let state = crate::window::u07_tests::read(&shell, &mut cx, "renameState", &[]);
    let state = flea::jsondoc::parse(&state).unwrap();
    assert_eq!(
        state
            .get("listingState")
            .and_then(flea::jsondoc::Json::as_str),
        Some("error")
    );
    assert_eq!(
        state.get("index").and_then(flea::jsondoc::Json::as_f64),
        Some(-1.)
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn pb_places_legacy_remove_keeps_original_record_and_atomic_operation(cx: &mut TestAppContext) {
    let (shell, mut cx) = menu_fixture(cx, true);
    let (writes, queued) = std::sync::mpsc::channel();
    let (_updates, updates) = async_channel::unbounded();
    shell.update(&mut cx, |shell, _| {
        shell.settings.worker = Some(crate::window::settings::store::Worker { writes, updates });
    });
    cx.simulate_keystrokes("down down down enter");
    cx.run_until_parked();
    let (_, _, operation) = queued
        .try_recv()
        .expect("the chosen row must reach the settings writer");
    let operation = operation.expect("favorite removal must use the locked operation lane");
    assert_eq!(
        operation.get("op").and_then(flea::jsondoc::Json::as_str),
        Some("remove")
    );
    assert_eq!(
        operation.get("expected"),
        Some(&flea::jsondoc::parse(r#"[{"path":"/target","label":"Work"}]"#).unwrap())
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn uish_misc_a_bad_favourite_in_settings_says_why_and_opens_nothing(cx: &mut TestAppContext) {
    let (shell, mut cx) = menu_fixture(cx, true);
    let before = crate::window::u07_tests::read(&shell, &mut cx, "path", &[]);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.launch.settings.data = flea::jsondoc::parse(
                r#"{"places":{"favourites":[{"label":"Unopenable","path":"relative/unopenable"}]}}"#,
            )
            .unwrap();
            shell.retire_menu(window, cx);
            shell.open_settings(window, cx);
            shell.settings.panel.as_ref().unwrap().update(cx, |view, cx| {
                view.panel.show_section("places");
                cx.notify();
            });
        })
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx));
    let centre =
        crate::window::u07_tests::read(&shell, &mut cx, "settingsRowCentre", &["favourite:0"]);
    assert!(
        !centre.is_empty(),
        "the painted favorite must have a pointer target"
    );
    crate::window::u07_tests::press(&mut cx, &centre, 1);
    cx.run_until_parked();
    let said = crate::window::u07_tests::read(&shell, &mut cx, "lastMessage", &[]);
    assert!(said.starts_with("Could not open Unopenable · "), "{said}");
    assert_eq!(
        crate::window::u07_tests::read(&shell, &mut cx, "path", &[]),
        before
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
