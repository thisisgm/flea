//! A window key between two presses ends a pair, a sidebar with focus follows a moved or removed window key, and the setting has its own mark.
use super::*;
use crate::window::dispatch::test_shell::{land, row, sent};
use flea::keys::user;

fn bind(shell: &Entity<Shell>, cx: &mut VisualTestContext, toml: &str) {
    shell.update_in(cx, |shell, window, cx| {
        crate::window::user_keys::test_fixture::seed(shell, cx);
        shell.user_keys.facts.keys = user::parse(toml);
        shell.user_keys_changed(window, cx);
    });
}

fn listed(cx: &mut TestAppContext, preset: &str) -> (Entity<Shell>, VisualTestContext) {
    let settings = format!(r#""keys":"{preset}","view":"list""#);
    let (shell, mut cx) = open_root_with(cx, &settings, None);
    land(&shell, &mut cx, "/files", vec![row("a.txt", false)], 1);
    shell.update(&mut cx, |shell, _| {
        *shell.panes[0].as_mut().unwrap().selected = vec![0]
    });
    bind(
        &shell,
        &mut cx,
        "[[ctrlshift]]\nkey = \"M\"\naction = \"minimizeWindow\"\n",
    );
    requested(&mut cx);
    let _ = sent();
    (shell, cx)
}

const WINDOW_KEYS: [(&str, &str); 2] = [
    ("f11", "toggleFullscreen"),
    ("ctrl-shift-m", "minimizeWindow"),
];

#[gpui::test]
fn a_window_key_between_the_presses_ends_the_trash_pair(cx: &mut TestAppContext) {
    let (shell, mut cx) = listed(cx, "default");
    let trash = |lines: &[String]| lines.iter().any(|line| line.contains(r#""c":"trash""#));
    for (key, action) in WINDOW_KEYS {
        cx.simulate_keystrokes("d");
        cx.simulate_keystrokes(key);
        assert_eq!(requested(&mut cx), [action]);
        cx.simulate_keystrokes("d");
        assert!(!trash(&sent()), "the d after {key} only arms again");
        // The same clock and seat still pair up, so only the window key kept the file.
        cx.simulate_keystrokes("d");
        assert!(trash(&sent()), "d d still moves to Trash after {key}");
        shell.update(&mut cx, |shell, _| shell.operations.fileops.disarm());
    }
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn a_window_key_between_the_presses_ends_every_vim_pair(cx: &mut TestAppContext) {
    let (shell, mut cx) = listed(cx, "vim");
    let armed = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, _| {
            shell.keyboard.pending().map(|(action, _)| action)
        })
    };
    for (press, arm) in [("p", "pasteArm"), ("y", "copyArm"), ("d", "cutArm")] {
        for (key, action) in WINDOW_KEYS {
            cx.simulate_keystrokes(press);
            assert_eq!(armed(&mut cx), Some(arm));
            cx.simulate_keystrokes(key);
            assert_eq!(requested(&mut cx), [action]);
            assert_eq!(armed(&mut cx), None, "{key} ends {arm}");
            cx.simulate_keystrokes(press);
            assert_eq!(
                armed(&mut cx),
                Some(arm),
                "the {press} after {key} is a first press"
            );
            shell.update(&mut cx, |shell, _| shell.keyboard.disarm());
        }
    }
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

fn focus_rail(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| {
        window.focus(&shell.focus, cx);
        shell.keyboard.context = flea::keys::Context::Listing;
    });
    draw(cx);
    cx.simulate_keystrokes("tab");
    draw(cx);
    cx.update(|window, cx| {
        let shell = shell.read(cx);
        assert!(shell.dual_focus.rail.contains_focused(window, cx));
        assert_eq!(shell.keyboard.context, flea::keys::Context::Rail);
    });
}

#[gpui::test]
fn the_sidebar_honours_f11_removed_moved_and_untouched(cx: &mut TestAppContext) {
    let (shell, mut cx) = listed(cx, "default");
    let f11 = |action: &str| {
        format!(
            "[[preset]]\nmods = \"none\"\nkey = \"F11\"\naction = \"{action}\"\nreplaces = \"toggleFullscreen\"\n"
        )
    };
    let reloads = |lines: &[String]| lines.iter().any(|line| line.contains(r#""c":"list""#));
    for (toml, window_request, reload) in [
        (String::new(), Some("toggleFullscreen"), false),
        (f11("none"), None, false),
        (f11("toggleMaximize"), Some("toggleMaximize"), false),
        (f11("copy"), None, false),
        (f11("reload"), None, true),
    ] {
        bind(&shell, &mut cx, &toml);
        focus_rail(&shell, &mut cx);
        requested(&mut cx);
        let _ = sent();
        cx.simulate_keystrokes("f11");
        cx.run_until_parked();
        let lines = sent();
        assert_eq!(requested(&mut cx), Vec::from_iter(window_request), "{toml}");
        assert_eq!(reloads(&lines), reload, "{toml}: {lines:?}");
    }
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[test]
fn the_setting_wears_a_mark_no_other_display_row_has() {
    use flea::ui_logic_settings_pages::pages;
    let data = flea::uischema::defaults();
    for hyprland_session in [false, true] {
        let state = pages::State {
            hyprland_session,
            ..pages::State::new(&data)
        };
        let rows = pages::display_rows(&state);
        let own = rows.iter().find(|row| row.id == "display.windowControls");
        let mark = own.unwrap().glyph;
        assert!(!mark.is_empty());
        let wearing = rows.iter().filter(|row| row.glyph == mark);
        assert_eq!(wearing.count(), 1, "{mark}");
    }
}
