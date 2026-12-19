use super::*;
use crate::g2::plugin_settings::{
    page::Key,
    page_tests::{builtins, go, opened, Recorder},
};
use flea::ui_logic_plugin_settings::{flux, pages::Row};

#[test]
fn opens_flux_settings_and_dispatches_live_folder_and_daemon_controls() {
    let wire = Recorder::default();
    let mut page = opened(&wire, builtins("{}"));
    go(&mut page, &wire, FLUX);
    assert_eq!(page.key(Key::Enter, &wire), Effect::Flux(Command::Refresh));
    assert!(page
        .rows()
        .iter()
        .any(|row| matches!(row, Row::Fact { value, .. } if value.contains("flux-cli"))));
    assert!(page
        .rows()
        .iter()
        .any(|row| row.id() == flux::RECEIVING_ID && !row.focusable()));

    page.flux = Page {
        installed: true,
        folder: "/mnt/Flux Inbox".into(),
        status: Some(flea::ui_logic_send_share::flux::status(
            r#"{"devices":[{"id":"p","paired":true,"online":true}]}"#,
            0,
            "",
        )),
        ..Page::default()
    };
    page.rebuild();
    assert!(page.rows().iter().any(
        |row| matches!(row, Row::Action { id, value, available: true, .. }
        if id == flux::FOLDER_ID && value == "/mnt/Flux Inbox")
    ));
    go(&mut page, &wire, flux::FOLDER_ID);
    assert_eq!(
        page.key(Key::Enter, &wire),
        Effect::Open("/mnt/Flux Inbox".into())
    );
    go(&mut page, &wire, flux::DISCOVER_ID);
    assert_eq!(page.key(Key::Enter, &wire), Effect::Flux(Command::Discover));
    go(&mut page, &wire, flux::RECEIVING_ID);
    page.key(Key::Left, &wire);
    assert_eq!(page.take_effect(), Effect::Flux(Command::Off));

    page.flux.status = Some(flea::ui_logic_send_share::flux::status(
        "",
        1,
        "fluxd is off",
    ));
    page.rebuild();
    assert!(page
        .rows()
        .iter()
        .any(|row| row.id() == flux::DISCOVER_ID && !row.focusable()));
    page.key(Key::Right, &wire);
    assert_eq!(page.take_effect(), Effect::Flux(Command::On));
}

#[gpui::test]
fn flux_opens_the_received_folder_in_the_active_pane(cx: &mut gpui::TestAppContext) {
    use crate::backend::Backend;
    use crate::g2::device_rail::bfx_net_tests::Root;
    use crate::g2::plugin_settings::page_tests::listing;
    use crate::state::tests::shell_with;
    use flea::json::field_str;

    let root = Root::new();
    let folder = root.0.join("Flux Inbox");
    std::fs::create_dir(&folder).unwrap();
    let path = folder.to_str().unwrap();
    let (backend, mut lines) = Backend::test_lines();
    let (shell, cx) = cx.add_window_view(|_, cx| shell_with(backend, cx));
    shell.update_in(cx, |shell, window, cx| {
        shell.open_settings(window, cx);
        let panel = shell.settings.panel.clone().unwrap();
        panel.update(cx, |view, _| view.panel.show_section("plugins"));
        shell.sync_settings(window, cx);
        shell.settings_plugins_reply(&listing(1, builtins("{}")), cx);
        let pane = shell.settings.plugins.pane.clone().unwrap();
        pane.update(cx, |view, cx| {
            view.set_flux(
                Page {
                    installed: true,
                    folder: path.into(),
                    ..Page::default()
                },
                cx,
            );
            view.page.reveal(FLUX, flux::FOLDER_ID);
            view.key(Key::Enter, cx);
        });
    });
    cx.run_until_parked();
    assert!(!shell.read_with(cx, |shell, _| shell.settings.opened));
    assert!(std::iter::from_fn(&mut lines).any(|line| {
        field_str(&line, "c").as_deref() == Some("list")
            && field_str(&line, "path").as_deref() == Some(path)
    }));
}
