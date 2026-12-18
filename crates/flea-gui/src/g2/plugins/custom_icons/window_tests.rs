use super::*;
use crate::{
    backend::Backend,
    g2::{
        change_icon::tests::Fixture,
        context_menus::{app_icons, menu::Face},
    },
    state::{tests::shell_with, Shell},
    window::{columns_tests::host, frame_feedback::perf_tests, root::Root, startup::View},
};
use flea::{
    jsondoc::{self, Json},
    protocol::Reply,
    ui_logic_context_menus::{fit::Rect, Entry, Text},
    ui_logic_settings_pages::edit,
};
use gpui::{px, size, AppContext, Entity, TestAppContext, VisualTestContext, Window};
use std::{fs, path::Path};

fn mount<'a>(
    cx: &'a mut TestAppContext,
    path: &Path,
    rows: Vec<RowFacts>,
    enabled: bool,
) -> (
    Entity<Root>,
    Entity<Shell>,
    &'a mut VisualTestContext,
    impl FnMut() -> Option<String> + use<>,
) {
    let (backend, requests) = Backend::test_lines();
    cx.update(crate::state::constructor_fixture::isolated_services);
    let path = path.to_str().unwrap();
    let (root, cx) = cx.add_window_view(|window, cx| {
        let shell = cx.new(|cx| {
            let mut shell = shell_with(backend, cx);
            shell.launch.settings.columns = 3;
            let patch = edit::setting("display.customIcons", Json::Bool(enabled));
            shell.launch.settings.data =
                flea::uistate::patched(&shell.launch.settings.data, &patch).unwrap();
            let host = shell.panes[0].as_mut().unwrap();
            host.pane = crate::pane::Pane::new(path.into(), 646.);
            host.pane.clock.use_manual();
            host.pane
                .receive(Reply::Listed {
                    path: path.into(),
                    total: rows.len(),
                })
                .unwrap();
            host.pane
                .receive(Reply::Rows {
                    start: 0,
                    listing: 3,
                    rows,
                })
                .unwrap();
            host.changed(&shell.locale);
            host.nav
                .after_reply(&mut host.pane, path, &mut host.selected);
            shell.path_labels[0] = path.into();
            window.focus(&shell.focus, cx);
            shell
        });
        cx.set_reduce_motion(true);
        Root { shell }
    });
    cx.simulate_resize(size(px(1400.), px(700.)));
    let shell = root.read_with(cx, |root, _| root.shell.clone());
    frame(cx);
    (root, shell, cx, requests)
}

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

fn open_flyout(shell: &Shell, window: &Window) -> f32 {
    let typeface = shell.active_typeface();
    let env = shell.menu_env(&typeface);
    let mut menu = shell.menu.menu.borrow_mut();
    menu.open(
        Face::File,
        vec![Entry {
            action: "openWith".into(),
            submenu: Some(vec![Entry {
                icon: Some("/missing/menu.png".into()),
                ..Entry::leaf("app.desktop", Text::Data("App".into()))
            }]),
            ..Entry::leaf("openWith", Text::Data("Open with".into()))
        }],
        (20., 20.),
        Rect {
            x: 0.,
            y: 0.,
            w: 1100.,
            h: 700.,
        },
        "custom-icons",
        &env,
        window,
    );
    menu.act("menuRight", None, "custom-icons", &env, window);
    menu.flyout.as_ref().unwrap().card.built.metrics.slot
}

#[gpui::test]
fn cached_shell_keeps_a_pending_folder_and_listing_raster_through_menu_close(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new();
    let pending = fixture.0.join("pending");
    let path = pending.to_str().unwrap();
    fs::create_dir(&pending).unwrap();
    fs::write(pending.join(".directory"), "[Desktop Entry]\nIcon=star\n").unwrap();
    let raster = "/missing/listing.png";
    let (release, hold) = async_channel::bounded(1);
    cx.update(|cx| {
        replace_overrides(
            Overrides::from([(
                fixture.0.join("fixed").to_str().unwrap().into(),
                raster.into(),
            )]),
            cx,
        );
        cx.global_mut::<Service>().folders.completion_gate = Some(hold);
    });
    let (root, shell, cx, _requests) = mount(
        cx,
        &fixture.0,
        vec![host::row("pending", true), host::row("fixed", false)],
        true,
    );
    let size = shell.read_with(cx, |shell, _| {
        shell.panes[0]
            .as_ref()
            .unwrap()
            .list
            .borrow()
            .drawn
            .metrics
            .mark
    });
    let mark = cx.update(|window, cx| {
        let service = cx.global::<Service>();
        assert_eq!(service.folders.started, [path]);
        assert_eq!(folders::lookup(path, cx), None);
        assert!(app_icons::is_protected(raster, size, window, cx));
        open_flyout(shell.read(cx), window)
    });
    let before = perf_tests::builds();
    root.update(cx, |_, cx| cx.notify());
    frame(cx);
    assert!(cx.update(|window, cx| app_icons::is_protected("/missing/menu.png", mark, window, cx)));
    root.update(cx, |root, cx| {
        root.shell.read(cx).menu.menu.borrow_mut().close();
        cx.notify();
    });
    frame(cx);
    let after = perf_tests::builds();
    assert!(after[0] > before[0]);
    assert_eq!(after[1], before[1], "Root must replay cached Shell");
    cx.update(|window, cx| {
        assert!(app_icons::is_protected(raster, size, window, cx));
        assert!(!app_icons::is_protected(
            "/missing/menu.png",
            mark,
            window,
            cx
        ));
    });

    release.try_send(()).unwrap();
    frame(cx);
    assert!(
        perf_tests::builds()[1] > after[1],
        "the answer must wake Shell"
    );
    cx.update(|_, cx| {
        assert_eq!(folders::lookup(path, cx).as_deref(), Some("star"));
        assert_eq!(cx.global::<Service>().folders.started, [path]);
    });
}

#[gpui::test]
fn columns_reentry_requests_folder_times_and_reload_updates_the_parent_row(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new();
    let parent = fixture.0.join("P");
    let active = parent.join("D");
    fs::create_dir_all(&active).unwrap();
    let metadata = active.join(".directory");
    fs::write(&metadata, "[Desktop Entry]\nIcon=star\n").unwrap();
    cx.update(|cx| replace_overrides(Overrides::new(), cx));
    let (_root, shell, cx, mut requests) =
        mount(cx, &active, vec![host::row("file", false)], false);
    edit_shell(&shell, cx, |shell, window, cx| {
        shell.set_view(View::Columns, window, cx)
    });
    frame(cx);
    let initial: Vec<_> = std::iter::from_fn(&mut requests).collect();
    let parent = parent.to_str().unwrap();
    assert!(initial.iter().any(|line| is_peek(line, parent, false)));
    edit_shell(&shell, cx, |shell, window, cx| {
        answer_parent(shell, parent, window, cx);
        shell.set_view(View::List, window, cx);
        shell.change_settings(
            edit::setting("display.customIcons", Json::Bool(true)),
            window,
            cx,
        );
    });
    frame(cx);
    assert!(std::iter::from_fn(&mut requests).all(|line| !is_peek(&line, parent, true)));
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(!host.columns.as_ref().unwrap().area.folder_mtimes);
    });
    edit_shell(&shell, cx, |shell, window, cx| {
        shell.set_view(View::Columns, window, cx)
    });
    frame(cx);
    assert!(std::iter::from_fn(&mut requests).any(|line| is_peek(&line, parent, true)));
    edit_shell(&shell, cx, |shell, window, cx| {
        answer_parent(shell, parent, window, cx)
    });
    frame(cx);

    let path = active.to_str().unwrap();
    let icon = |cx: &mut VisualTestContext| cx.update(|_, cx| folders::lookup(path, cx));
    assert_eq!(icon(cx).as_deref(), Some("star"));
    fs::write(metadata, "[Desktop Entry]\nIcon=bookmark\n").unwrap();
    frame(cx);
    assert_eq!(icon(cx).as_deref(), Some("star"));
    edit_shell(&shell, cx, |shell, window, cx| {
        shell.reload_folder(0, window, cx)
    });
    frame(cx);
    assert_eq!(icon(cx).as_deref(), Some("bookmark"));
}

fn edit_shell(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    change: impl FnOnce(&mut Shell, &mut Window, &mut gpui::Context<Shell>),
) {
    cx.update(|window, cx| shell.update(cx, |shell, cx| change(shell, window, cx)));
}

fn answer_parent(
    shell: &mut Shell,
    parent: &str,
    window: &mut Window,
    cx: &mut gpui::Context<Shell>,
) {
    let paths = shell.panes[0]
        .as_ref()
        .unwrap()
        .columns
        .as_ref()
        .unwrap()
        .area
        .drawn
        .clone();
    assert!(paths.iter().any(|path| path == parent));
    for path in paths {
        let rows = [("D", true)];
        host::peek(
            shell,
            &path,
            if path == parent { &rows } else { &[] },
            false,
            window,
            cx,
        );
    }
}

fn is_peek(line: &str, path: &str, with_times: bool) -> bool {
    let Ok(doc) = jsondoc::parse(line) else {
        return false;
    };
    doc.get("c").and_then(Json::as_str) == Some("peek")
        && doc.get("path").and_then(Json::as_str) == Some(path)
        && doc
            .get("folderMtime")
            .and_then(Json::as_bool)
            .unwrap_or(false)
            == with_times
}
