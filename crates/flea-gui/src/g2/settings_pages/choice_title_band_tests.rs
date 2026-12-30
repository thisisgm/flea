//! The choice popup leaves the window buttons live and restores its row on dismissal.
use super::{panel::Side, scroll_tests::draw, SettingsView};
use crate::{
    g2::context_menus::element::PAINTED,
    path::chrome::MINIMIZE,
    state::Shell,
    window::{
        dispatch::test_shell::land,
        lifecycle::Phase,
        window_controls::{
            tests::{controls, decorate, drive::catalog, mounted, requested, CLIENT},
            Layout,
        },
    },
};
use gpui::{point, px, size, Decorations, Entity, Modifiers, TestAppContext, VisualTestContext};

const ROW: &str = "display.windowControls";

fn mount(
    cx: &mut TestAppContext,
    locale: &str,
    decorations: Decorations,
) -> (Entity<Shell>, Entity<SettingsView>, VisualTestContext) {
    let (shell, mut cx) = mounted(
        cx,
        r#""windowControls":"auto","textSize":{"mode":20}"#,
        "list",
    );
    land(&shell, &mut cx, "/files", Vec::new(), 1);
    if locale == "ar" {
        let catalog = catalog(locale);
        shell.update(&mut cx, |shell, cx| {
            shell.apply_locale(
                crate::window::locale::Snapshot {
                    revision: 2,
                    catalog,
                },
                cx,
            );
        });
    }
    cx.update(|_, cx| cx.set_global(Layout::parse(":minimize,maximize,close").unwrap()));
    cx.simulate_resize(size(px(560.), px(720.)));
    decorate(&mut cx, decorations);
    cx.simulate_keystrokes("ctrl-,");
    let view = shell.read_with(&cx, |shell, _| {
        assert!(shell.settings.opened);
        shell.settings.panel.clone().unwrap()
    });
    view.update(&mut cx, |view, cx| {
        let panel = &mut view.panel;
        panel.show_section("display");
        panel.side = Side::Pane;
        panel.cursor = panel.rows.iter().position(|row| row.id == ROW).unwrap();
        panel.reveal();
        cx.notify();
    });
    draw(&mut cx);
    (shell, view, cx)
}

fn open_choice(view: &Entity<SettingsView>, cx: &mut VisualTestContext) {
    PAINTED.with(|frames| frames.borrow_mut().clear());
    cx.simulate_keystrokes("enter");
    draw(cx);
    let fit = view.read_with(cx, |view, _| {
        assert!(view.choice_menu.opened());
        view.choice_menu.menu.borrow().card.as_ref().unwrap().frame
    });
    PAINTED.with(|frames| {
        let frame = *frames.borrow().last().expect("choice menu painted");
        assert_eq!(frame.top(), px(fit.y), "menu paints in window coordinates");
    });
}

fn assert_choice_focus(view: &Entity<SettingsView>, cx: &mut VisualTestContext) {
    view.update_in(cx, |view, window, _| {
        assert_eq!(view.panel.side, Side::Pane);
        let row = &view.panel.rows[view.panel.cursor];
        assert_eq!(row.id, ROW);
        assert_eq!(row.selected, "auto");
        assert!(view.focus.is_focused(window));
    });
}

#[gpui::test]
fn settings_choice_leaves_window_buttons_live_on_the_first_click(cx: &mut TestAppContext) {
    for locale in ["en", "ar"] {
        let (shell, view, mut cx) = mount(cx, locale, CLIENT);
        let mirror = locale == "ar";
        assert_eq!(cx.update(|window, _| window.layout_mirrored()), mirror);
        open_choice(&view, &mut cx);
        let at = controls(&shell, &mut cx)
            .into_iter()
            .find(|(index, _)| *index == MINIMIZE)
            .unwrap()
            .1
            .center();
        let at = point(if mirror { px(560.) - at.x } else { at.x }, at.y);
        cx.simulate_click(at, Modifiers::none());
        assert_eq!(requested(&mut cx), ["minimizeWindow"], "{locale}");
        assert!(shell.read_with(&cx, |shell, _| shell.settings.opened));
        assert!(view.read_with(&cx, |view, _| view.choice_menu.opened()));
        assert_choice_focus(&view, &mut cx);

        let band = cx.update(|window, cx| crate::window::title_band::band(window, cx));
        assert!(band > px(0.));
        cx.simulate_click(point(px(1.), band + px(1.)), Modifiers::none());
        draw(&mut cx);
        assert!(!view.read_with(&cx, |view, _| view.choice_menu.opened()));
        assert!(shell.read_with(&cx, |shell, _| shell.settings.opened));
        assert_choice_focus(&view, &mut cx);

        open_choice(&view, &mut cx);
        let corner = if mirror { px(0.5) } else { px(559.5) };
        cx.simulate_click(point(corner, px(0.)), Modifiers::none());
        cx.run_until_parked();
        assert_ne!(
            shell.read_with(&cx, |shell, _| shell.lifecycle.phase()),
            Phase::Open,
            "{locale}"
        );
        shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
    }
}

#[gpui::test]
fn settings_choice_dismisses_when_the_live_work_area_changes(cx: &mut TestAppContext) {
    let (shell, view, mut cx) = mount(cx, "en", Decorations::Server);
    let assert_closed = |cx: &mut VisualTestContext, change| {
        assert!(
            !view.read_with(cx, |view, _| view.choice_menu.opened()),
            "choice still open after {change}"
        );
        PAINTED.with(|frames| assert!(frames.borrow().is_empty()));
        assert!(shell.read_with(cx, |shell, _| shell.settings.opened));
        assert_choice_focus(&view, cx);
    };
    open_choice(&view, &mut cx);
    PAINTED.with(|frames| frames.borrow_mut().clear());
    let handle = cx.update(|window, _| window.window_handle());
    cx.platform()
        .window(handle)
        .unwrap()
        .simulate_decorations_change(CLIENT);
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx));
    assert!(cx.update(|window, cx| crate::window::title_band::band(window, cx)) > px(0.));
    assert_closed(&mut cx, "decoration change");

    open_choice(&view, &mut cx);
    PAINTED.with(|frames| frames.borrow_mut().clear());
    cx.simulate_resize(size(px(560.), px(580.)));
    cx.update(|window, cx| window.draw(cx));
    assert_closed(&mut cx, "viewport resize");
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
