//! The four window commands from the pointer, the keyboard, a rebound key and the Command Palette.
use super::*;
use crate::{
    palette::Theme,
    theme_gate::contrast::contrast,
    window::dispatch::test_shell::{land, row},
};
use flea::{i18n::I18n, keys::user};
use gpui::{point, px, size, KeyDownEvent, Keystroke, Modifiers, MouseButton, Point};
use std::sync::Arc;

const ALWAYS: &str = r#""windowControls":"always""#;

fn center(shell: &Entity<Shell>, cx: &mut VisualTestContext, wanted: usize) -> Point<Pixels> {
    let drawn = controls(shell, cx);
    let (_, bounds) = drawn.iter().find(|(index, _)| *index == wanted).unwrap();
    // A mirrored window reports logical bounds; the pointer lands on the painted side.
    let at = bounds.center();
    cx.update(|window, _| match window.layout_mirrored() {
        true => point(window.viewport_size().width - at.x, at.y),
        false => at,
    })
}

fn press(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

#[gpui::test]
fn each_button_runs_its_own_request_once(cx: &mut TestAppContext) {
    let (shell, mut cx) = mounted(cx, ALWAYS, "list");
    decorate(&mut cx, CLIENT);
    for (index, action) in [
        (MINIMIZE, "minimizeWindow"),
        (MAXIMIZE, "toggleMaximize"),
        (FULLSCREEN, "toggleFullscreen"),
    ] {
        let at = center(&shell, &mut cx, index);
        press(&mut cx, at);
        assert_eq!(requested(&mut cx), [action]);
        // A press that slides off its button does nothing.
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        let away = at + point(px(0.), px(120.));
        cx.simulate_mouse_move(away, Some(MouseButton::Left), Modifiers::default());
        cx.simulate_mouse_up(away, MouseButton::Left, Modifiers::default());
        assert!(requested(&mut cx).is_empty(), "{action}");
    }
    let at = center(&shell, &mut cx, CLOSE);
    press(&mut cx, at);
    assert!(closing(&shell, &mut cx), "Close ends the window");
}

/// Whether the window has begun to close; its backend may still be draining.
pub(super) fn closing(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    use crate::window::lifecycle::Phase;
    shell.read_with(cx, |shell, _| shell.lifecycle.phase() != Phase::Open)
}

fn fullscreen(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, _| window.is_fullscreen())
}

#[gpui::test]
fn f11_enters_and_leaves_fullscreen_in_every_view(cx: &mut TestAppContext) {
    for view in ["list", "grid", "columns", "dual"] {
        let (shell, mut cx) = mounted(cx, "", view);
        land(
            &shell,
            &mut cx,
            "/files",
            vec![row("a", true), row("b.txt", false)],
            1,
        );
        for expected in [true, false] {
            cx.simulate_keystrokes("f11");
            assert_eq!(fullscreen(&mut cx), expected, "{view}");
            assert_eq!(requested(&mut cx), ["toggleFullscreen"], "{view}");
        }
        cx.simulate_event(KeyDownEvent {
            keystroke: Keystroke::parse("f11").unwrap(),
            is_held: true,
            prefer_character_input: false,
        });
        assert!(
            requested(&mut cx).is_empty(),
            "{view}: a held key never flickers the window"
        );
        shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
    }
}

type IsOpen = fn(&Shell, &App) -> bool;

#[gpui::test]
fn f11_answers_over_text_settings_and_the_palette_and_changes_none_of_them(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx) = mounted(cx, "", "list");
    land(&shell, &mut cx, "/files", vec![row("a", true)], 1);
    let covers: [(&str, IsOpen); 3] = [
        ("ctrl-l", |shell, cx| {
            let chrome = shell.chrome.view.as_ref().unwrap().read(cx);
            chrome.path.read(cx).editing()
        }),
        ("ctrl-,", |shell, _| shell.settings.opened),
        ("ctrl-shift-p", |shell, _| shell.settings.sheet.is_some()),
    ];
    for (keys, open) in covers {
        cx.simulate_keystrokes(keys);
        draw(&mut cx);
        for expected in [true, false] {
            cx.simulate_keystrokes("f11");
            assert_eq!(fullscreen(&mut cx), expected, "{keys}");
            assert!(shell.read_with(&cx, open), "{keys} stays open");
        }
        cx.simulate_keystrokes("escape");
        draw(&mut cx);
        assert!(!shell.read_with(&cx, open), "{keys} closes as before");
    }
}

fn bind(shell: &Entity<Shell>, cx: &mut VisualTestContext, toml: &str) {
    shell.update_in(cx, |shell, window, cx| {
        crate::window::user_keys::test_fixture::seed(shell, cx);
        shell.user_keys.facts.keys = user::parse(toml);
        shell.user_keys_changed(window, cx);
    });
}

#[gpui::test]
fn every_window_command_takes_a_key_of_its_own_and_f11_can_be_moved(cx: &mut TestAppContext) {
    let (shell, mut cx) = mounted(cx, "", "list");
    land(&shell, &mut cx, "/files", vec![row("a", true)], 1);
    bind(
        &shell,
        &mut cx,
        "[[ctrlshift]]\nkey = \"F\"\naction = \"toggleFullscreen\"\n\
         [[ctrlshift]]\nkey = \"M\"\naction = \"minimizeWindow\"\n\
         [[ctrlshift]]\nkey = \"X\"\naction = \"toggleMaximize\"\n\
         [[preset]]\nmods = \"none\"\nkey = \"F11\"\naction = \"toggleMaximize\"\n\
         [[ctrlshift]]\nkey = \"W\"\naction = \"closeWindow\"\n",
    );
    for (keys, action) in [
        ("ctrl-shift-f", "toggleFullscreen"),
        ("ctrl-shift-m", "minimizeWindow"),
        ("ctrl-shift-x", "toggleMaximize"),
        ("f11", "toggleMaximize"),
    ] {
        cx.simulate_keystrokes(keys);
        assert_eq!(requested(&mut cx), [action], "{keys}");
    }
    cx.simulate_keystrokes("ctrl-shift-w");
    assert!(closing(&shell, &mut cx));
}

#[gpui::test]
fn the_command_palette_lists_and_runs_all_four(cx: &mut TestAppContext) {
    let (shell, mut cx) = mounted(cx, "", "list");
    land(&shell, &mut cx, "/files", vec![row("a", true)], 1);
    for action in [
        "minimizeWindow",
        "toggleMaximize",
        "toggleFullscreen",
        "closeWindow",
    ] {
        cx.simulate_keystrokes("ctrl-shift-p");
        cx.run_until_parked();
        shell.update(&mut cx, |shell, cx| {
            let view = shell.settings.sheet.clone().unwrap();
            view.update(cx, |view, cx| {
                let rows = &view.sheet.ranked;
                let row = rows
                    .iter()
                    .position(|row| row.action == action && !row.disabled);
                view.sheet.cursor = row.unwrap_or_else(|| panic!("{action} is not listed"));
                view.sheet.moved = true;
                cx.notify();
            });
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        if action != "closeWindow" {
            assert_eq!(requested(&mut cx), [action]);
        }
    }
    assert!(closing(&shell, &mut cx));
}

#[gpui::test]
fn arrows_reach_the_buttons_and_tab_never_starts_on_close(cx: &mut TestAppContext) {
    let (shell, mut cx) = mounted(cx, ALWAYS, "list");
    decorate(&mut cx, CLIENT);
    let focused = |cx: &mut VisualTestContext| {
        draw(cx);
        shell.read_with(cx, |shell, cx| {
            let chrome = shell.chrome.view.as_ref().unwrap().read(cx);
            let frame = chrome.frame.borrow();
            frame.controls.iter().position(|control| control.focused)
        })
    };
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.enter_chrome(false, window, cx)
    });
    let entry = focused(&mut cx).unwrap();
    assert!(
        entry < MINIMIZE,
        "Shift+Tab enters at the toolbar, not at {entry}"
    );
    for expected in [MINIMIZE, MAXIMIZE, FULLSCREEN, CLOSE] {
        cx.simulate_keystrokes("right");
        assert_eq!(focused(&mut cx), Some(expected));
    }
    cx.simulate_keystrokes("left");
    cx.simulate_keystrokes("enter");
    assert_eq!(requested(&mut cx), ["toggleFullscreen"]);
    // A titlebar arriving takes the focused button away, so the keyboard goes back to the toolbar.
    decorate(&mut cx, Decorations::Server);
    let left = focused(&mut cx);
    assert!(left.is_none_or(|index| index < MINIMIZE), "{left:?}");
}

pub(super) fn themes() -> Vec<(String, Theme)> {
    let text = include_str!("../../../../tests/fixtures/theme-palettes.json");
    let fixture = flea::jsondoc::parse(text).unwrap();
    let flea::jsondoc::Json::Obj(palettes) = fixture.get("palettes").unwrap() else {
        panic!("palettes is an object")
    };
    let mut themes: Vec<_> = palettes
        .iter()
        .map(|(name, body)| (name.clone(), Theme::from_text(body.as_str().unwrap())))
        .collect();
    use flea::desktop_theme::{resolve, Desktop, PortalAppearance, SCHEME_DARK, SCHEME_LIGHT};
    for (name, scheme) in [("stock dark", SCHEME_DARK), ("stock light", SCHEME_LIGHT)] {
        let portal = PortalAppearance {
            scheme,
            contrast: 0,
            accent: None,
        };
        let body = resolve(None, false, &Desktop::default(), Some(portal));
        themes.push((name.into(), Theme::from_desktop_palette(&body, false).0));
    }
    themes
}

#[gpui::test]
fn every_button_mark_clears_three_to_one_at_rest_and_under_focus(cx: &mut TestAppContext) {
    let (shell, mut cx) = mounted(cx, ALWAYS, "list");
    decorate(&mut cx, CLIENT);
    let themes = themes();
    assert_eq!(themes.len(), 25);
    for (name, theme) in themes {
        cx.update(|_, cx| cx.set_global(theme));
        let colors = crate::controls::Colors::for_theme(theme, theme.background, theme.foreground);
        for focus in [None, Some(MINIMIZE), Some(CLOSE)] {
            shell.update_in(&mut cx, |shell, window, cx| {
                let chrome = shell.chrome.view.as_ref().unwrap().read(cx);
                let handle = focus.map_or(shell.focus.clone(), |index| chrome.focus[index].clone());
                window.focus(&handle, cx);
            });
            draw(&mut cx);
            for index in MINIMIZE..=CLOSE {
                let ink = shell.read_with(&cx, |shell, cx| {
                    let chrome = shell.chrome.view.as_ref().unwrap().read(cx);
                    let ink = chrome.frame.borrow().controls[index].mark_ink;
                    ink.unwrap()
                });
                let lifted = |focused, hovered, pressed| {
                    crate::controls::button_paint(
                        colors,
                        flea::ui_logic_file_ops::card::ButtonState {
                            focused,
                            hovered,
                            pressed,
                            ..Default::default()
                        },
                    )
                    .ground
                };
                let grounds = match focus == Some(index) {
                    true => vec![lifted(true, false, false), lifted(true, true, false)],
                    false => vec![
                        theme.chrome(),
                        lifted(false, true, false),
                        lifted(false, true, true),
                    ],
                };
                for ground in grounds {
                    let got = contrast(ink, ground);
                    assert!(
                        got >= 3.,
                        "{name}, button {index}, focus {focus:?}: {got:.3}"
                    );
                }
            }
        }
    }
}

/// The catalog the shipped window loads for `code`; "pseudo" is English with every text made longer.
pub(crate) fn catalog(code: &str) -> Arc<I18n> {
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let root = crate::window::user_keys_tests::scratch();
    let language = if code == "pseudo" { "ru" } else { code };
    let own = root.join("ru");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(root.join("language"), language).unwrap();
    let mut catalogs = vec![repo.join("i18n")];
    if code == "pseudo" {
        let english = std::fs::read_to_string(repo.join("i18n/en/flea.json")).unwrap();
        let longer = english.replace("\": \"", "\": \"[longer longer] ");
        std::fs::write(own.join("flea.json"), longer).unwrap();
        catalogs.insert(0, root.clone());
    }
    let catalog = I18n::load(flea::i18n::Paths {
        omarchy: repo.join("src/keys/fixtures/keycaps"),
        language_file: root.join("language"),
        catalogs,
    });
    crate::window::user_keys_tests::cleanup(&root);
    assert_eq!(catalog.language(), language);
    assert_eq!(
        catalog.tr("window.restore").starts_with("[longer"),
        code == "pseudo"
    );
    Arc::new(catalog)
}

#[gpui::test]
fn no_header_control_overlaps_another_at_any_size_side_or_language(cx: &mut TestAppContext) {
    let left = Layout::parse("close,minimize,maximize:").unwrap();
    let split = Layout::parse("close:minimize,maximize").unwrap();
    for text in [14, 20] {
        let display = format!(r#"{ALWAYS},"textSize":{{"mode":{text}}}"#);
        let (shell, mut cx) = mounted(cx, &display, "grid");
        decorate(&mut cx, CLIENT);
        for (revision, code) in [(2, "en"), (3, "pseudo"), (4, "ar")] {
            let catalog = catalog(code);
            shell.update(&mut cx, |shell, cx| {
                shell.apply_locale(crate::window::locale::Snapshot { revision, catalog }, cx)
            });
            for layout in [Layout::default(), left, split] {
                cx.update(|_, cx| cx.set_global(layout));
                for (width, height) in [(1280., 800.), (820., 720.), (560., 720.), (420., 500.)] {
                    cx.simulate_resize(size(px(width), px(height)));
                    draw(&mut cx);
                    let case = format!("{code} {width} text {text} {layout:?}");
                    assert_eq!(
                        cx.update(|window, _| window.layout_mirrored()),
                        code == "ar"
                    );
                    let drawn = controls(&shell, &mut cx);
                    for (at, (index, bounds)) in drawn.iter().enumerate() {
                        assert!(
                            bounds.left() >= px(0.) && bounds.right() <= px(width),
                            "{case}: {index}"
                        );
                        for (other, beside) in &drawn[at + 1..] {
                            assert!(!bounds.intersects(beside), "{case}: {index} meets {other}");
                        }
                    }
                    let shown = buttons(&shell, &mut cx).len();
                    assert!(width < 560. || shown == 4, "{case}: {shown} buttons");
                }
            }
        }
        shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
    }
}
