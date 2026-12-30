use super::*;
use crate::g2::plugin_settings::{
    page::Key,
    page_tests::{builtins, go, opened, Recorder},
};
use flea::ui_logic_plugin_settings::{flux, pages::Row};

#[gpui::test]
fn opens_flux_settings_and_dispatches_live_folder_and_daemon_controls(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::{px, size, SharedString, TruncateFrom};
    use std::rc::Rc;

    let folder = format!("/home/gm/{}Downloads", "long-parent-directory/".repeat(10));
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
        .any(|row| row.id() == flux::SERVICE_ID && !row.focusable()));

    page.flux = Page {
        installed: true,
        folder: folder.clone(),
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
        if id == flux::FOLDER_ID && value == &folder)
    ));
    go(&mut page, &wire, flux::FOLDER_ID);
    assert_eq!(page.key(Key::Enter, &wire), Effect::Open(folder.clone()));
    go(&mut page, &wire, flux::DISCOVER_ID);
    assert_eq!(page.key(Key::Enter, &wire), Effect::Flux(Command::Discover));
    go(&mut page, &wire, flux::SERVICE_ID);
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

    let index = page
        .rows()
        .iter()
        .position(|row| row.id() == flux::FOLDER_ID)
        .unwrap();
    let (pane, mut cx) = cx.add_window_view(|window, cx| {
        use crate::g2::plugin_settings::{seam::Tokens, view::PluginsPane};
        let palette = crate::list::Palette::inherited(&window.text_style(), Default::default());
        let mut pane = PluginsPane::new(
            crate::g2::plugin_settings::page_tests::english(),
            Rc::new(wire),
            Tokens::interim(&palette),
            0.,
            cx,
        );
        pane.page = page;
        pane
    });
    for width in [590., 340.] {
        cx.simulate_resize(size(px(width), px(700.)));
        crate::g2::plugin_settings::choice_tests::draw(&mut cx);
        cx.update(|window, cx| {
            let pane = pane.read(cx);
            let label = pane.probe.bounds(&format!("fact-test:{index}:2")).unwrap();
            let parent = pane.probe.bounds("flux-folder-parent").unwrap();
            let leaf = pane.probe.bounds("flux-folder-leaf").unwrap();
            let style = window.text_style();
            let body = pane.input_typeface.body;
            let width_of = |text: &str| {
                window
                    .text_system()
                    .shape_line(
                        text.to_owned().into(),
                        body,
                        &[style.to_run(text.len())],
                        None,
                    )
                    .width
            };
            assert!(
                label.size.width >= width_of("Open received folder"),
                "{width}: {label:?}"
            );
            assert!(
                leaf.size.width >= width_of("/Downloads"),
                "{width}: {leaf:?}"
            );
            let (path, _) = folder.rsplit_once('/').unwrap();
            let (shown, _) = window
                .text_system()
                .line_wrapper(style.font(), body)
                .truncate_line(
                    SharedString::from(path.to_owned()),
                    parent.size.width,
                    "\u{2026}",
                    &[style.to_run(path.len())],
                    TruncateFrom::End,
                );
            assert!(shown.ends_with('\u{2026}'), "{width}: {shown}");
            assert_eq!(parent.right(), leaf.left());
        });
    }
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
    let (shell, mut cx) = cx.add_window_view(|_, cx| shell_with(backend, cx));
    shell.update_in(&mut cx, |shell, window, cx| {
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
    assert!(!shell.read_with(&cx, |shell, _| shell.settings.opened));
    assert!(std::iter::from_fn(&mut lines).any(|line| {
        field_str(&line, "c").as_deref() == Some("list")
            && field_str(&line, "path").as_deref() == Some(path)
    }));
}

#[gpui::test]
fn flux_search_tracks_cold_and_warm_targets_through_refresh_and_enter(
    cx: &mut gpui::TestAppContext,
) {
    use crate::g2::plugin_settings::{
        page_tests::{english, listing},
        seam::Tokens,
    };
    use std::{cell::RefCell, rc::Rc};

    let wire = Rc::new(Recorder::default());
    let sent = wire.clone();
    let (pane, mut cx) = cx.add_window_view(move |window, cx| {
        let palette =
            crate::list::Palette::inherited(&window.text_style(), crate::palette::Theme::default());
        PluginsPane::new(english(), sent, Tokens::interim(&palette), 8., cx)
    });
    let effects = Rc::new(RefCell::new(Vec::new()));
    let seen = effects.clone();
    cx.update(|_, cx| {
        cx.subscribe(&pane, move |_, effect: &Effect, _| {
            seen.borrow_mut().push(effect.clone())
        })
        .detach();
    });
    let live = Page {
        installed: true,
        folder: "/mnt/Flux Inbox".into(),
        status: Some(flea::ui_logic_send_share::flux::status(
            r#"{"devices":[]}"#,
            0,
            "",
        )),
        ..Page::default()
    };
    let off = Page {
        status: Some(flea::ui_logic_send_share::flux::status(
            "",
            1,
            "fluxd is off",
        )),
        ..live.clone()
    };
    pane.update_in(&mut cx, |view, _, cx| {
        view.receive(&listing(1, builtins("{}")), cx)
    });
    for warm in [false, true] {
        for (row, settled, expected) in [
            (flux::FOLDER_ID, &live, Effect::Open(live.folder.clone())),
            (flux::DISCOVER_ID, &live, Effect::Flux(Command::Discover)),
            (flux::SERVICE_ID, &off, Effect::Flux(Command::On)),
        ] {
            effects.borrow_mut().clear();
            pane.update_in(&mut cx, |view, _, cx| {
                view.set_flux(
                    if warm {
                        settled.clone()
                    } else {
                        Page::default()
                    },
                    cx,
                );
                view.open_at(FLUX, row, cx);
                assert!(view.begin_flux(Command::Refresh, cx));
                view.key(Key::Enter, cx);
                view.set_flux(settled.clone(), cx);
                assert_eq!(view.page.focus, row);
                view.key(Key::Enter, cx);
                assert_eq!(view.page.open.as_deref(), Some(FLUX));
            });
            assert_eq!(
                *effects.borrow(),
                [Effect::Flux(Command::Refresh), expected]
            );
        }
    }
    pane.update_in(&mut cx, |view, _, cx| {
        view.open_at(FLUX, flux::FOLDER_ID, cx);
        assert!(view.begin_flux(Command::Refresh, cx));
        view.key(Key::Down, cx);
        assert_eq!(view.page.focus, flux::FOLDER_ID);
        view.set_flux(live, cx);
        assert_eq!(view.page.focus, flux::FOLDER_ID);
        view.key(Key::Escape, cx);
        assert!(view.page.open.is_none());
    });
    assert_eq!(
        wire.lines.borrow().len(),
        1,
        "only the initial list request"
    );
}
