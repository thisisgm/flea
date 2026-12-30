//! End-to-end Command Palette tests: shortcuts, fuzzy search, bound + unbound actions, eligibility, navigation, focus restore.
use super::tests::english;
use crate::{backend::Backend, state::Shell};
use flea::{
    keys::{self, Context as KeyContext, Frontend, Input, Match, CONTROL, SHIFT},
    ui_logic_rail_places::{
        order::{Heading, RailSection},
        rail::RailEntry,
        recent::Visit,
    },
    ui_logic_settings_pages::palette::SheetMode,
};
use gpui::{Entity, TestAppContext, VisualTestContext};

const REGULAR: u32 = 0o100644;

pub(super) fn shell_with_files(
    names: &[&str],
    cx: &mut TestAppContext,
) -> (
    Entity<Shell>,
    VisualTestContext,
    impl FnMut() -> Vec<String> + use<>,
) {
    let (backend, mut read) = Backend::test_lines();
    let owned: Vec<String> = names.iter().map(|s| (*s).to_owned()).collect();
    let (shell, cx) = cx.add_window_view(|window, cx| {
        let mut shell = crate::state::tests::shell_with(backend, cx);
        shell.locale.catalog = english();
        shell.launch.settings.data = flea::uischema::defaults();
        let host = shell.panes[0].as_mut().unwrap();
        let held = &host.pane.held;
        let rows: Vec<flea::protocol::RowFacts> = owned
            .iter()
            .map(|name| flea::protocol::RowFacts {
                name: name.clone(),
                mode: REGULAR,
                ..Default::default()
            })
            .collect();
        host.pane.held = std::rc::Rc::new(crate::list::pane::Held {
            listing: held.listing,
            total: rows.len(),
            start: 0,
            rows,
        });
        let join = crate::window::rail::mount(
            shell.locale.catalog.clone(),
            &shell.launch.settings.data,
            0,
            cx,
        );
        join.places.update(cx, |producer, cx| {
            producer.fixture_home("/home/test", "", cx);
            producer.replace_sections(
                vec![RailSection {
                    heading: Heading::Key("places.heading.places"),
                    rows: vec![RailEntry {
                        label_key: "places.row.home",
                        path: "/home/test".into(),
                        ..Default::default()
                    }],
                }],
                cx,
            );
            producer.places.update(cx, |places, _| {
                places.history = vec![Visit {
                    path: "/files/photo.png".into(),
                    stamp: String::new(),
                }];
            });
        });
        shell.slots.rail = Some(gpui::AnyView::from(join.host.clone()));
        shell.rail = Some(join);
        window.activate_window();
        window.focus(&shell.focus, cx);
        shell
    });
    cx.run_until_parked();
    (shell, cx, move || std::iter::from_fn(&mut read).collect())
}

#[test]
fn command_palette_binds_ctrl_shift_p_without_breaking_print_or_colon_in_any_preset() {
    for preset in keys::PRESETS {
        for ctx in [KeyContext::Listing, KeyContext::Rail] {
            assert_eq!(
                keys::lookup(
                    preset,
                    ctx,
                    Frontend::Gui,
                    Input {
                        key: "P",
                        text: "",
                        modifiers: CONTROL | SHIFT,
                    },
                ),
                Match::Action("commandPalette"),
                "{preset} ({ctx:?}): Ctrl+Shift+P opens Command Palette"
            );
        }
        assert_eq!(
            keys::lookup(
                preset,
                KeyContext::Listing,
                Frontend::Gui,
                Input {
                    key: "P",
                    text: "",
                    modifiers: CONTROL,
                },
            ),
            Match::Action("print"),
            "{preset}: Ctrl+P keeps Print"
        );
        assert_eq!(
            keys::lookup(
                preset,
                KeyContext::Listing,
                Frontend::Gui,
                Input {
                    key: "Colon",
                    text: ":",
                    modifiers: 0,
                },
            ),
            Match::Action("pathBar"),
            "{preset}: : keeps Go to folder"
        );
        assert_eq!(
            keys::lookup(
                preset,
                KeyContext::Listing,
                Frontend::Gui,
                Input {
                    key: "Question",
                    text: "?",
                    modifiers: SHIFT,
                },
            ),
            Match::Action("keymapSheet"),
            "{preset}: ? keeps Keyboard Shortcuts"
        );
    }
}

#[gpui::test]
fn command_palette_opens_with_ctrl_shift_p_indexes_unbound_menus_and_keeps_question_mark_shortcuts(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx, _) = shell_with_files(&["notes.txt", "archive.tar.gz"], cx);
    // ? still opens Keyboard Shortcuts mode.
    shell.update_in(&mut cx, |shell, window, cx| shell.open_sheet(window, cx));
    cx.run_until_parked();
    shell.read_with(&cx, |shell, cx| {
        let view = shell.settings.sheet.as_ref().expect("sheet open");
        assert_eq!(view.read(cx).sheet.mode, SheetMode::Shortcuts);
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(shell.read_with(&cx, |s, _| s.settings.sheet.is_none()));

    // Ctrl+Shift+P opens Command Palette mode directly with grouped commands.
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    shell.read_with(&cx, |shell, cx| {
        let view = shell.settings.sheet.as_ref().expect("palette open");
        let sheet = &view.read(cx).sheet;
        assert_eq!(sheet.mode, SheetMode::Palette);
        assert!(sheet.keyboard.is_none());
        assert!(
            !sheet.ranked.is_empty(),
            "empty query shows grouped commands"
        );
        assert!(
            sheet.palette_head(0).is_some(),
            "empty query renders category headings"
        );
        assert!(
            sheet
                .ranked
                .iter()
                .all(|row| row.action != "commandPalette"),
            "palette does not list itself"
        );
        // Unbound context-menu actions are indexed with blank keycaps.
        for menu_id in ["permissions", "copyTo", "moveTo", "duplicate"] {
            let found = sheet
                .ranked
                .iter()
                .enumerate()
                .find(|(_, row)| row.menu_action == menu_id || row.action == menu_id);
            assert!(found.is_some(), "palette indexes {menu_id}");
        }
        // Bound actions show live keycaps.
        let term = sheet
            .ranked
            .iter()
            .position(|row| row.action == "openTerminal")
            .expect("openTerminal listed");
        assert!(
            !sheet.result_keys(term).is_empty(),
            "openTerminal shows shortcut keycaps"
        );
    });
}

#[gpui::test]
fn command_palette_fuzzy_search_keyboard_navigation_and_escape_focus_restore(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx, _) = shell_with_files(&["notes.txt"], cx);
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();

    // Backspace on empty query keeps palette open.
    cx.simulate_keystrokes("backspace");
    cx.run_until_parked();
    assert!(shell.read_with(&cx, |s, _| s.settings.sheet.is_some()));

    // Down / Ctrl+N / Up / Ctrl+P navigate rows without triggering Print.
    let initial = shell.read_with(&cx, |s, cx| {
        s.settings.sheet.as_ref().unwrap().read(cx).sheet.cursor
    });
    cx.simulate_keystrokes("down ctrl-n");
    cx.run_until_parked();
    let after_down = shell.read_with(&cx, |s, cx| {
        s.settings.sheet.as_ref().unwrap().read(cx).sheet.cursor
    });
    assert_eq!(after_down, initial + 2);

    cx.simulate_keystrokes("ctrl-p up");
    cx.run_until_parked();
    let after_up = shell.read_with(&cx, |s, cx| {
        s.settings.sheet.as_ref().unwrap().read(cx).sheet.cursor
    });
    assert_eq!(after_up, initial);

    // Fuzzy subsequence search finds unbound context-menu actions.
    cx.simulate_keystrokes("p r m s");
    cx.run_until_parked();
    shell.read_with(&cx, |shell, cx| {
        let sheet = &shell.settings.sheet.as_ref().unwrap().read(cx).sheet;
        assert_eq!(sheet.query, "prms");
        assert!(
            sheet
                .ranked
                .iter()
                .any(|row| row.menu_action == "permissions"),
            "fuzzy query prms finds Permissions: {:?}",
            sheet
                .ranked
                .iter()
                .map(|r| &r.menu_action)
                .collect::<Vec<_>>()
        );
    });

    // Escape closes the palette and restores focus cleanly to the listing shell.
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    shell.read_with(&cx, |shell, _| {
        assert!(shell.settings.sheet.is_none());
    });
    cx.update(|window, cx| {
        assert!(
            shell.read(cx).focus.is_focused(window),
            "Escape restores focus to the main listing"
        );
    });
}

#[gpui::test]
fn command_palette_executes_bound_and_unbound_actions_and_blocks_ineligible_rows(
    cx: &mut TestAppContext,
) {
    // 1. Empty folder: row-dependent actions are dimmed and Enter does NOT execute or close.
    let (empty_shell, mut cx, _) = shell_with_files(&[], cx);
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    cx.simulate_keystrokes("r e n a m e");
    cx.run_until_parked();
    empty_shell.read_with(&cx, |shell, cx| {
        let sheet = &shell.settings.sheet.as_ref().unwrap().read(cx).sheet;
        let rename = sheet
            .ranked
            .iter()
            .find(|r| r.action == "rename")
            .expect("rename listed");
        assert!(rename.disabled, "rename is disabled on empty folder");
        assert!(!rename.reason.is_empty(), "disabled row carries reason");
    });
    // Select disabled rename row and press Enter: palette stays open safely.
    empty_shell.update(&mut cx, |shell, cx| {
        shell
            .settings
            .sheet
            .as_ref()
            .unwrap()
            .update(cx, |view, _| {
                view.sheet.cursor = view
                    .sheet
                    .ranked
                    .iter()
                    .position(|r| r.action == "rename")
                    .unwrap();
            });
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(
        empty_shell.read_with(&cx, |s, _| s.settings.sheet.is_some()),
        "Enter on disabled row does not close or run"
    );

    // 2. Non-empty folder: execute a bound action (viewGrid) via Enter.
    let (shell, mut cx, mut sent) = shell_with_files(&["notes.txt"], &mut cx);
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    cx.simulate_keystrokes("g r i d");
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    shell.read_with(&cx, |shell, _| {
        assert!(shell.settings.sheet.is_none(), "Enter closes palette");
        assert_eq!(shell.view, crate::window::startup::View::Grid);
    });

    // 3. Execute an unbound context-menu action (permissions) via Enter.
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    cx.simulate_keystrokes("p e r m i s");
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    shell.read_with(&cx, |shell, _| {
        assert!(shell.settings.sheet.is_none(), "Enter closes palette");
        assert!(
            shell.menu.captured.is_some(),
            "unbound context-menu action captured snapshot for delivery"
        );
        assert_eq!(
            shell.menu.pending.as_ref(),
            Some(&("permissions".to_owned(), String::new()))
        );
    });
    assert!(
        sent().iter().any(|line| line.contains(r#""c":"menuaction""#) && line.contains(r#""op":"snapshot""#)),
        "unbound context-menu action starts backend menu snapshot"
    );
}

#[gpui::test]
fn command_palette_from_rail_restores_rail_focus_on_escape(cx: &mut TestAppContext) {
    let (shell, mut cx, _) = shell_with_files(&["notes.txt"], cx);
    shell.update_in(&mut cx, |shell, window, cx| {
        let rail = shell.dual_focus.rail.clone();
        shell.focus_rail(true, cx);
        shell.keyboard.context = KeyContext::Rail;
        window.focus(&rail, cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    shell.read_with(&cx, |shell, cx| {
        let view = shell
            .settings
            .sheet
            .as_ref()
            .expect("real Ctrl+Shift+P opens Command Palette from focused rail");
        assert!(view.read(cx).sheet.is_palette());
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    shell.read_with(&cx, |shell, _| {
        assert!(shell.settings.sheet.is_none());
        assert_eq!(shell.keyboard.context, KeyContext::Rail);
    });
}
