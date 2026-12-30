//! Window buttons never stand beside a titlebar the desktop draws, on any desktop and under every setting.
use super::*;
use crate::{
    path::chrome::{Inputs, CLOSE, CONTROL_COUNT, FULLSCREEN, MAXIMIZE, MINIMIZE},
    window::dispatch::test_shell::open_root_with,
};
use gpui::{App, Bounds, Entity, Global, Pixels, TestAppContext, Tiling, VisualTestContext};
use std::cell::RefCell;

#[derive(Default)]
struct Requests(RefCell<Vec<String>>);
impl Global for Requests {}

pub(super) fn record(action: &str, cx: &App) {
    if let Some(requests) = cx.try_global::<Requests>() {
        requests.0.borrow_mut().push(action.into());
    }
}

/// The window requests made since the last call.
pub(crate) fn requested(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|_, cx| {
        if !cx.has_global::<Requests>() {
            cx.set_global(Requests::default());
        }
        cx.global::<Requests>().0.take()
    })
}

pub(crate) const CLIENT: Decorations = Decorations::Client {
    tiling: Tiling {
        top: false,
        left: false,
        right: false,
        bottom: false,
    },
};

/// A session's name, the variables it sets, and whether Auto may draw there.
type Session = (&'static str, &'static [(&'static str, &'static str)], bool);
const SESSIONS: [Session; 27] = [
    (
        "Ubuntu GNOME",
        &[
            ("XDG_CURRENT_DESKTOP", "ubuntu:GNOME"),
            ("DESKTOP_SESSION", "ubuntu"),
        ],
        true,
    ),
    (
        "Fedora GNOME",
        &[
            ("XDG_CURRENT_DESKTOP", "GNOME"),
            ("DESKTOP_SESSION", "gnome"),
        ],
        true,
    ),
    (
        "Zorin GNOME",
        &[("XDG_CURRENT_DESKTOP", "zorin:GNOME")],
        true,
    ),
    ("Pop GNOME", &[("XDG_CURRENT_DESKTOP", "pop:GNOME")], true),
    (
        "KDE Plasma",
        &[
            ("XDG_CURRENT_DESKTOP", "KDE"),
            ("DESKTOP_SESSION", "plasma"),
        ],
        true,
    ),
    (
        "Xfce",
        &[("XDG_CURRENT_DESKTOP", "XFCE"), ("DESKTOP_SESSION", "xfce")],
        true,
    ),
    ("Cinnamon", &[("XDG_CURRENT_DESKTOP", "X-Cinnamon")], true),
    ("MATE", &[("XDG_CURRENT_DESKTOP", "MATE")], true),
    ("LXQt", &[("XDG_CURRENT_DESKTOP", "LXQt")], true),
    ("COSMIC", &[("XDG_CURRENT_DESKTOP", "COSMIC")], true),
    ("Pantheon", &[("XDG_CURRENT_DESKTOP", "Pantheon")], true),
    ("no desktop named", &[], true),
    (
        "empty sockets",
        &[("SWAYSOCK", ""), ("NIRI_SOCKET", "")],
        true,
    ),
    (
        "Hyprland socket",
        &[("HYPRLAND_INSTANCE_SIGNATURE", "abc_1")],
        false,
    ),
    (
        "Hyprland name",
        &[("XDG_CURRENT_DESKTOP", "Hyprland")],
        false,
    ),
    (
        "Hyprland uwsm",
        &[("DESKTOP_SESSION", "hyprland-uwsm")],
        false,
    ),
    (
        "Sway socket",
        &[("SWAYSOCK", "/run/user/1000/sway-ipc.sock")],
        false,
    ),
    (
        "Sway name",
        &[("XDG_CURRENT_DESKTOP", "sway:wlroots")],
        false,
    ),
    (
        "Niri socket",
        &[("NIRI_SOCKET", "/run/user/1000/niri.sock")],
        false,
    ),
    ("Niri name", &[("XDG_SESSION_DESKTOP", "niri")], false),
    ("River", &[("XDG_CURRENT_DESKTOP", "river")], false),
    (
        "i3 socket",
        &[("I3SOCK", "/run/user/1000/i3/ipc-socket.1")],
        false,
    ),
    ("i3 name", &[("DESKTOP_SESSION", "none+i3")], false),
    (
        "bspwm and dwm",
        &[("XDG_SESSION_DESKTOP", "bspwm"), ("DESKTOP_SESSION", "dwm")],
        false,
    ),
    (
        "Qtile path",
        &[("DESKTOP_SESSION", "/usr/share/xsessions/qtile")],
        false,
    ),
    (
        "awesome and xmonad",
        &[
            ("XDG_CURRENT_DESKTOP", "awesome"),
            ("DESKTOP_SESSION", "xmonad"),
        ],
        false,
    ),
    (
        "herbstluftwm and LeftWM",
        &[
            ("XDG_CURRENT_DESKTOP", "LeftWM"),
            ("DESKTOP_SESSION", "herbstluftwm"),
        ],
        false,
    ),
];

fn session(variables: &[(&str, &str)], omarchy: bool) -> Desktop {
    Desktop::read(omarchy, |name| {
        let found = variables.iter().find(|(known, _)| *known == name);
        found.map(|(_, value)| (*value).to_owned())
    })
}

#[test]
fn no_session_ever_draws_buttons_under_a_desktop_titlebar() {
    let tiled = Decorations::Client {
        tiling: Tiling::tiled(),
    };
    for (name, variables, floating) in SESSIONS {
        for omarchy in [false, true] {
            let desktop = session(variables, omarchy);
            for mode in [Mode::Auto, Mode::Always, Mode::Never] {
                let case = format!("{name}, omarchy {omarchy}, {mode:?}");
                let unread =
                    || panic!("{case}: only Automatic without a titlebar reads the session");
                assert!(!drawn(mode, Decorations::Server, unread), "{case}");
                let expected = match mode {
                    Mode::Auto => floating && !omarchy,
                    Mode::Always => true,
                    Mode::Never => false,
                };
                for client in [CLIENT, tiled] {
                    assert_eq!(drawn(mode, client, || desktop), expected, "{case}");
                }
            }
        }
    }
}

#[test]
fn each_tiling_name_and_socket_alone_marks_the_session() {
    for name in TILING_NAMES {
        for variable in DESKTOP_NAMES {
            assert_eq!(
                session(&[(variable, name)], false),
                Desktop::Tiling,
                "{variable}={name}"
            );
        }
    }
    for socket in TILING_SOCKETS {
        assert_eq!(
            session(&[(socket, "x")], false),
            Desktop::Tiling,
            "{socket}"
        );
    }
    // A name only counts as a whole word: neither of these is a tiling session.
    for name in ["riverside", "swayed", "GNOME-Classic:GNOME"] {
        assert_eq!(
            session(&[("XDG_CURRENT_DESKTOP", name)], false),
            Desktop::Floating,
            "{name}"
        );
    }
}

#[test]
fn the_stored_word_names_the_mode_and_always_and_never_read_no_session() {
    for (text, mode) in [
        (r#"{}"#, Mode::Auto),
        (r#"{"display":{"windowControls":"auto"}}"#, Mode::Auto),
        (r#"{"display":{"windowControls":"always"}}"#, Mode::Always),
        (r#"{"display":{"windowControls":"never"}}"#, Mode::Never),
    ] {
        let stored = Mode::stored(&flea::jsondoc::parse(text).unwrap());
        assert_eq!(stored, mode, "{text}");
        if mode != Mode::Auto {
            let unread = || panic!("{text}: the session was read");
            assert_eq!(drawn(mode, CLIENT, unread), mode == Mode::Always, "{text}");
        }
    }
}

/// A mounted window with `mode` stored, on a floating desktop unless a test says otherwise.
pub(crate) fn mounted(
    cx: &mut TestAppContext,
    display: &str,
    view: &str,
) -> (Entity<Shell>, VisualTestContext) {
    let settings = format!(r#""keys":"default","view":"{view}","display":{{{display}}}"#);
    let (shell, mut cx) = open_root_with(cx, &settings, None);
    shell.update(&mut cx, |shell, _| {
        shell.chrome.window_controls.desktop = Some(Desktop::Floating);
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    requested(&mut cx);
    draw(&mut cx);
    (shell, cx)
}

pub(crate) fn draw(cx: &mut VisualTestContext) {
    for _ in 0..2 {
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx);
        });
        cx.run_until_parked();
    }
}

pub(crate) fn decorate(cx: &mut VisualTestContext, decorations: Decorations) {
    let handle = cx.update(|window, _| window.window_handle());
    cx.platform()
        .window(handle)
        .unwrap()
        .simulate_decorations_change(decorations);
    cx.run_until_parked();
    draw(cx);
}

pub(crate) fn inputs(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Inputs {
    shell.read_with(cx, |shell, cx| {
        shell.chrome.view.as_ref().unwrap().read(cx).inputs
    })
}

/// Every drawn control's bounds, by its chrome index.
pub(crate) fn controls(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> Vec<(usize, Bounds<Pixels>)> {
    shell.read_with(cx, |shell, cx| {
        let chrome = shell.chrome.view.as_ref().unwrap().read(cx);
        let frame = chrome.frame.borrow();
        (0..CONTROL_COUNT)
            .filter(|&index| frame.controls[index].visible)
            .map(|index| (index, frame.controls[index].bounds.unwrap()))
            .collect()
    })
}

pub(crate) fn buttons(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<usize> {
    let drawn = controls(shell, cx).into_iter().map(|(index, _)| index);
    drawn.filter(|index| *index >= MINIMIZE).collect()
}

#[gpui::test]
fn the_header_follows_the_live_decorations_and_gives_the_space_back(cx: &mut TestAppContext) {
    let (shell, mut cx) = mounted(cx, r#""windowControls":"auto""#, "list");
    let before = controls(&shell, &mut cx);
    assert!(before.iter().all(|(index, _)| *index < MINIMIZE));
    decorate(&mut cx, CLIENT);
    assert_eq!(
        buttons(&shell, &mut cx),
        [MINIMIZE, MAXIMIZE, FULLSCREEN, CLOSE]
    );
    decorate(&mut cx, Decorations::Server);
    assert_eq!(
        controls(&shell, &mut cx),
        before,
        "a desktop titlebar leaves the toolbar as it was"
    );
}

#[gpui::test]
fn never_and_a_tiling_session_leave_every_toolbar_pixel_in_place(cx: &mut TestAppContext) {
    let (shell, mut cx) = mounted(cx, r#""windowControls":"never""#, "grid");
    let before = controls(&shell, &mut cx);
    decorate(&mut cx, CLIENT);
    assert_eq!(controls(&shell, &mut cx), before);
    for desktop in [Desktop::Tiling, Desktop::Omarchy] {
        shell.update(&mut cx, |shell, _| {
            shell.launch.settings.data = flea::uistate::from_file("{}");
            shell.view = crate::window::startup::View::Grid;
            shell.chrome.window_controls.desktop = Some(desktop);
        });
        draw(&mut cx);
        assert_eq!(controls(&shell, &mut cx), before, "{desktop:?}");
        assert!(inputs(&shell, &mut cx).window.is_none());
    }
}

fn choose(shell: &Entity<Shell>, cx: &mut VisualTestContext, mode: &str) {
    let patch = format!(r#"{{"display":{{"windowControls":"{mode}"}}}}"#);
    let patch = flea::jsondoc::parse(&patch).unwrap();
    shell.update_in(cx, |shell, window, cx| {
        shell.change_settings(patch, window, cx)
    });
}

#[gpui::test]
fn always_never_asks_for_the_frame_and_follows_only_the_desktop(cx: &mut TestAppContext) {
    // gpui reads a request for Client as granted before the desktop answers, so no code here may make one.
    for source in [
        include_str!("window_controls.rs"),
        include_str!("mod.rs"),
        include_str!("title_band.rs"),
    ] {
        for ask in [
            "request_decorations",
            "WindowDecorations",
            "window_decorations:",
        ] {
            assert!(!source.contains(ask), "{ask}");
        }
    }
    for stored in ["", r#""windowControls":"always""#] {
        let (shell, mut cx) = mounted(cx, stored, "list");
        for mode in ["always", "auto", "always"] {
            choose(&shell, &mut cx, mode);
            draw(&mut cx);
            cx.advance_clock(std::time::Duration::from_secs(1));
            draw(&mut cx);
            assert!(
                buttons(&shell, &mut cx).is_empty(),
                "{stored} {mode}: a titlebar stands"
            );
        }
        // The desktop takes its titlebar away and brings it back; the buttons change in the same frame.
        decorate(&mut cx, CLIENT);
        assert_eq!(buttons(&shell, &mut cx).len(), 4, "{stored}");
        decorate(&mut cx, Decorations::Server);
        assert!(buttons(&shell, &mut cx).is_empty(), "{stored}");
        shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
    }
}

#[gpui::test]
fn choosing_always_where_the_window_already_frames_itself_shows_no_gap(cx: &mut TestAppContext) {
    let (shell, mut cx) = mounted(cx, "", "list");
    decorate(&mut cx, CLIENT);
    for mode in ["always", "auto"] {
        choose(&shell, &mut cx, mode);
        draw(&mut cx);
        assert_eq!(buttons(&shell, &mut cx).len(), 4, "{mode}");
    }
    choose(&shell, &mut cx, "never");
    draw(&mut cx);
    assert!(buttons(&shell, &mut cx).is_empty());
}

#[path = "window_controls_drive_tests.rs"]
pub(crate) mod drive;

#[path = "window_controls_catalog_tests.rs"]
mod catalog_tests;

#[path = "window_controls_keys_tests.rs"]
mod keys;
#[path = "window_controls_titlebar_tests.rs"]
mod titlebar;
