//! Drive the sheet as a user would, from the window's key routing through the real writer and back.
use super::scroll_tests::draw;
use super::sheet_keyboard_mounted_tests::{opened, Open};
use crate::window::user_keys::test_fixture::samples;
use crate::window::user_keys_tests::{cleanup, scratch};
use flea::keys::{self, user};
use gpui::Modifiers;
use std::{fs, path::PathBuf};

struct Fixture {
    open: Open,
    path: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        cleanup(&self.path.parent().unwrap().to_owned());
    }
}

impl Fixture {
    fn new() -> Self {
        let path = scratch().join("keys.toml");
        fs::write(&path, "# keep this comment\n").unwrap();
        let mut open = opened(1200., 850.);
        open.handle
            .update(&mut open.cx, |root, window, cx| {
                root.shell.update(cx, |shell, cx| {
                    shell.user_keys.path = Some(path.clone());
                    shell.user_keys.seen = Some(user::write::seen(&path).unwrap());
                    shell.user_keys.sample_keys = Some(samples);
                    shell.open_sheet(window, cx);
                });
                open.view = root.shell.read(cx).settings.sheet.clone().unwrap();
            })
            .unwrap();
        draw(&mut open.cx);
        Self { open, path }
    }

    fn press(&mut self, keys: &str) {
        self.open.cx.simulate_keystrokes(keys);
        draw(&mut self.open.cx);
    }

    fn click(&mut self, target: &'static str) {
        let cx = &mut self.open.cx;
        let bounds = cx
            .debug_bounds(target)
            .unwrap_or_else(|| panic!("missing {target}"));
        cx.simulate_click(bounds.center(), Modifiers::none());
        draw(cx);
    }

    fn contents(&self) -> String {
        fs::read_to_string(&self.path).unwrap()
    }

    fn binding(&self, key: &str, mask: u8) -> Option<(String, bool)> {
        self.open.view.read_with(&self.open.cx, |view, _| {
            let board = view.sheet.keyboard.as_ref().unwrap();
            let cap = board.cap_of(key, Some(key))?;
            board
                .bound
                .iter()
                .find(|b| b.cap == cap && b.mask == mask)
                .map(|b| (b.action.clone(), b.user))
        })
    }

    fn search(&mut self, query: &str) {
        self.open.view.update(&mut self.open.cx, |view, cx| {
            view.sheet.typing = true;
            view.sheet.query_changed(query.into());
            cx.notify();
        });
        draw(&mut self.open.cx);
    }
}

#[test]
fn sheet_records_searches_and_resets_a_live_custom_shortcut() {
    let mut f = Fixture::new();
    f.click("sheet-search");
    f.press("s e t t i n g s enter");
    assert!(f.open.cx.debug_bounds("sheet-recording").is_some());
    f.press("ctrl-shift-y");
    assert_eq!(
        f.binding("y", keys::CONTROL | keys::SHIFT),
        Some(("settings".into(), true))
    );
    let text = f.contents();
    assert!(text.starts_with("# keep this comment\n"));
    assert_eq!(user::parse(&text).bindings[0].keys(), "ctrl-shift-y");
    f.search("ctrl-shift-y");
    f.open.view.read_with(&f.open.cx, |view, _| {
        assert_eq!(view.sheet.ranked[0].action, "settings");
        assert!(view.sheet.result_keys(0).contains("CTRL + SHIFT + Y"));
    });
    f.click("sheet-reset-settings");
    assert_eq!(f.binding("y", keys::CONTROL | keys::SHIFT), None);
    assert!(user::parse(&f.contents()).bindings.is_empty());
}

#[test]
fn sheet_conflict_replace_and_reset_all_restore_the_preset() {
    let mut f = Fixture::new();
    f.open.cx.update(|window, _| window.activate_window());
    f.search("settings");
    f.press("tab");
    f.assert_row_edge("sheet-action-settings", true);
    f.click("sheet-set-settings");
    assert!(f.open.cx.debug_bounds("sheet-recording").is_some());
    f.assert_row_edge("sheet-action-settings", false);
    f.press("ctrl-c");
    assert!(f.open.cx.debug_bounds("sheet-replace").is_some());
    f.assert_row_edge("sheet-action-settings", false);
    f.open.cx.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse("c").unwrap(),
    });
    draw(&mut f.open.cx);
    f.open.view.read_with(&f.open.cx, |view, _| {
        let sheet = &view.sheet;
        let board = sheet.keyboard.as_ref().unwrap();
        assert_eq!(sheet.held, keys::CONTROL);
        assert_eq!(sheet.chord, board.cap_of("c", Some("c")));
        assert_eq!(
            view.keyboard_looks(board),
            board.pressed(keys::CONTROL, sheet.chord)
        );
    });
    assert_eq!(f.contents(), "# keep this comment\n");
    f.click("sheet-replace");
    assert_eq!(
        f.binding("c", keys::CONTROL),
        Some(("settings".into(), true))
    );
    assert!(f.contents().contains("replaces = \"copy\""));
    f.search("ctrl-c");
    f.open.view.read_with(&f.open.cx, |view, _| {
        assert!(!view.sheet.ranked.iter().any(|row| row.action == "copy"));
    });
    f.search("rename");
    f.click("sheet-set-rename");
    f.press("ctrl-c");
    f.click("sheet-replace");
    assert_eq!(f.binding("c", keys::CONTROL), Some(("rename".into(), true)));
    assert_eq!(user::parse(&f.contents()).bindings.len(), 1);
    let before = f.contents();
    f.click("sheet-reset-all");
    assert_eq!(f.contents(), before);
    f.click("sheet-cancel");
    assert_eq!(f.contents(), before);
    f.click("sheet-reset-all");
    f.click("sheet-confirm-reset");
    assert_eq!(f.binding("c", keys::CONTROL), Some(("copy".into(), false)));
}

#[test]
fn sheet_refuses_a_concurrent_change_during_confirmation() {
    let mut f = Fixture::new();
    f.search("settings");
    f.click("sheet-set-settings");
    f.press("ctrl-c");
    fs::write(&f.path, "# other editor\n").unwrap();
    f.click("sheet-replace");
    assert_eq!(f.contents(), "# other editor\n");
    assert!(f.open.cx.debug_bounds("sheet-recording").is_some());
    f.press("escape");
    assert_eq!(f.binding("c", keys::CONTROL), Some(("copy".into(), false)));
}

#[test]
fn sheet_clicks_combine_layers_and_inspect_a_key_without_dispatching() {
    let mut f = Fixture::new();
    f.click("sheet-layer-1");
    f.click("sheet-cap-LFSH");
    f.click("sheet-cap-AB03");
    f.open.view.read_with(&f.open.cx, |view, _| {
        assert_eq!(view.sheet.layer(), keys::CONTROL | keys::SHIFT);
        assert_eq!(view.sheet.ranked[0].action, "copyPath");
        assert!(view.sheet.decided.is_none());
    });
    f.click("sheet-layer-0");
    f.open
        .view
        .read_with(&f.open.cx, |view, _| assert_eq!(view.sheet.layer(), 0));
}

#[test]
fn sheet_rebinds_slash_and_cancel_preserves_the_original_file() {
    let mut f = Fixture::new();
    f.search("settings");
    f.click("sheet-set-settings");
    f.press("alt-/");
    assert_eq!(f.binding("/", keys::ALT), Some(("settings".into(), true)));
    let before = f.contents();
    assert!(before.contains("[[alt]]\nkey = \"Slash\""), "{before}");
    f.click("sheet-set-settings");
    f.press("ctrl-c");
    f.click("sheet-cancel");
    assert_eq!(f.contents(), before);
    f.click("sheet-set-settings");
    f.press("ctrl-shift-y");
    assert_eq!(f.binding("/", keys::ALT), None);
    assert_eq!(
        f.binding("y", keys::CONTROL | keys::SHIFT),
        Some(("settings".into(), true))
    );
    f.click("sheet-filter-custom");
    f.open.view.read_with(&f.open.cx, |view, _| {
        assert_eq!(view.sheet.ranked.len(), 1);
        let board = view.sheet.keyboard.as_ref().unwrap();
        let cap = board.cap_of("y", Some("y")).unwrap();
        assert_eq!(
            board.looks(keys::CONTROL | keys::SHIFT, None)[cap],
            flea::ui_logic_settings_pages::sheet_keyboard::Look::Custom
        );
    });
}

#[test]
fn sheet_resamples_a_group_changed_while_unfocused_and_on_reopen() {
    fn iso(held: Modifiers, caps: gpui::Capslock) -> Option<Vec<(gpui::Keystroke, Modifiers)>> {
        let mut group = samples(held, caps)?;
        group.push((
            gpui::Keystroke {
                key: "section".into(),
                key_char: Some("\u{a7}".into()),
                modifiers: held,
                ..Default::default()
            },
            held,
        ));
        Some(group)
    }
    let mut fixture = Fixture::new();
    let open = &mut fixture.open;
    let iso_drawn = |open: &Open| {
        open.view.read_with(&open.cx, |view, _| {
            let faces = &view.sheet.keyboard.as_ref().unwrap().faces;
            faces
                .iter()
                .any(|face| face.cap.id == "LSGT" && face.legend == "\u{a7}")
                && faces.iter().filter(|face| face.cap.id == "RTRN").count() == 2
        })
    };
    assert!(!iso_drawn(open));
    open.cx.deactivate_window();
    open.handle
        .update(&mut open.cx, |root, window, cx| {
            root.shell.update(cx, |shell, cx| {
                shell.user_keys.sample_keys = Some(iso);
                shell.resample_shortcuts(window, cx);
            });
        })
        .unwrap();
    draw(&mut open.cx);
    assert!(iso_drawn(open));
    open.handle
        .update(&mut open.cx, |root, window, cx| {
            root.shell.update(cx, |shell, cx| {
                shell.user_keys.sample_keys = Some(samples);
                shell.open_sheet(window, cx);
            });
            open.view = root.shell.read(cx).settings.sheet.clone().unwrap();
        })
        .unwrap();
    draw(&mut open.cx);
    assert!(!iso_drawn(open));
}

#[test]
fn narrow_sheet_search_stays_in_place_and_can_record() {
    let mut f = Fixture::new();
    f.open
        .cx
        .simulate_resize(gpui::size(gpui::px(720.), gpui::px(540.)));
    draw(&mut f.open.cx);
    let layer = f.open.cx.debug_bounds("sheet-layer-0").unwrap();
    let row = f.open.cx.debug_bounds("sheet-action-cursorDown").unwrap();
    assert!(f.open.cx.debug_bounds("sheet-fade-0").is_some());
    f.click("sheet-search");
    assert_eq!(f.open.cx.debug_bounds("sheet-layer-0"), Some(layer));
    assert_eq!(f.open.cx.debug_bounds("sheet-action-cursorDown"), Some(row));
    f.press("s e t t i n g s enter");
    f.press("ctrl-shift-y");
    assert_eq!(
        f.binding("y", keys::CONTROL | keys::SHIFT),
        Some(("settings".into(), true))
    );
}

#[test]
fn shortcut_columns_and_controls_stay_put_across_layers_and_search() {
    let mut f = Fixture::new();
    let base = f.open.cx.debug_bounds("sheet-layer-0").unwrap();
    let width = |f: &Fixture| {
        f.open.view.read_with(&f.open.cx, |view, _| {
            view.sheet.bindings.width.as_ref().unwrap().1
        })
    };
    let full = width(&f);
    f.click("sheet-layer-1");
    assert_eq!(width(&f), full);
    f.press("ctrl-f");
    assert_eq!(f.open.cx.debug_bounds("sheet-layer-0"), Some(base));
    f.press("c o p y");
    assert_eq!(width(&f), full);
}

#[test]
fn hovering_copy_path_previews_its_keys_but_enter_still_edits_copy() {
    let mut f = Fixture::new();
    f.press("ctrl-f c o p y");
    for (selector, action) in [
        ("sheet-action-copyPath", "copyPath"),
        ("sheet-close", "copy"),
    ] {
        let cx = &mut f.open.cx;
        let target = cx.debug_bounds(selector).unwrap();
        cx.simulate_mouse_move(target.center(), None, Modifiers::none());
        draw(cx);
        f.open.view.read_with(cx, |view, _| {
            let sheet = &view.sheet;
            assert_eq!(sheet.ranked[sheet.cursor].action, "copy");
            assert!(!sheet.browsed);
            let board = sheet.keyboard.as_ref().unwrap();
            assert_eq!(view.keyboard_looks(board), board.looks_for(action, 0));
        });
        f.assert_row_edge("sheet-action-copy", false);
    }
    f.press("enter");
    assert!(f.open.cx.debug_bounds("sheet-recording").is_some());
    f.press("f6");
    assert_eq!(f.binding("f6", 0), Some(("copy".into(), true)));
}

#[test]
fn copy_to_other_and_move_to_other_are_bindable_in_default_and_bound_in_commander() {
    let mut f = Fixture::new();
    f.search("other pane");
    f.open.view.read_with(&f.open.cx, |view, _| {
        let actions: Vec<&str> = view
            .sheet
            .ranked
            .iter()
            .map(|r| r.action.as_str())
            .collect();
        assert!(actions.contains(&"copyToOther"), "{actions:?}");
        assert!(actions.contains(&"moveToOther"), "{actions:?}");
    });
    f.click("sheet-set-copyToOther");
    f.press("f6");
    assert_eq!(f.binding("f6", 0), Some(("copyToOther".into(), true)));
    f.click("sheet-set-moveToOther");
    f.press("f7");
    assert_eq!(f.binding("f7", 0), Some(("moveToOther".into(), true)));
    let written = user::parse(&f.contents());
    assert!(written.bindings.iter().any(|b| b.action == "copyToOther"));
    assert!(written.bindings.iter().any(|b| b.action == "moveToOther"));

    f.open
        .handle
        .update(&mut f.open.cx, |root, window, cx| {
            root.shell.update(cx, |shell, cx| {
                shell.user_keys.facts.keys = user::UserKeys::default();
                let patch = flea::jsondoc::Json::Obj(vec![(
                    "keys".into(),
                    flea::jsondoc::Json::Str("commander".into()),
                )]);
                shell.change_settings(patch, window, cx);
                shell.open_sheet(window, cx);
            });
            f.open.view = root.shell.read(cx).settings.sheet.clone().unwrap();
        })
        .unwrap();
    draw(&mut f.open.cx);
    assert_eq!(f.binding("f5", 0), Some(("copyToOther".into(), false)));
    assert_eq!(f.binding("f6", 0), Some(("moveToOther".into(), false)));
    assert_eq!(f.binding("f7", 0), Some(("newFolder".into(), false)));
    assert_eq!(f.binding("f8", 0), Some(("trash".into(), false)));
}

#[path = "sheet_clip_tests.rs"]
mod clip;

#[path = "sheet_alignment_tests.rs"]
mod alignment;

#[path = "sheet_repair_tests.rs"]
mod repair;

#[path = "sheet_control_paint_tests.rs"]
mod control_paint;

#[path = "sheet_pane_actions_tests.rs"]
mod pane_actions;
#[path = "sheet_unbound_tests.rs"]
mod unbound;
