//! The keyboard's search mounted in the whole window: key bindings only, Ctrl+F and Escape at every size, nothing run unpicked.
use super::scroll_tests::draw;
use super::sheet_keyboard_mounted_tests::{open, opened, Open};
use flea::ui_logic_settings_pages::{sheet::MenuEntry, Text};

#[test]
fn the_sheet_finds_key_bindings_only_wherever_a_keyboard_is_known() {
    // "zyxmenu" finds a synthetic menu row in the command palette and no bindable command.
    let found = |width: f32, height: f32, keyboard: bool| {
        let mut sheet = opened(width, height);
        sheet.view.update(&mut sheet.cx, |view, _| {
            view.sheet.sources.menus = vec![MenuEntry {
                label: Text::data("Zyxmenu Item"),
                action: "zyxmenu".into(),
                ..Default::default()
            }];
        });
        if !keyboard {
            sheet
                .view
                .update(&mut sheet.cx, |view, _| view.sheet.set_keyboard(None));
            draw(&mut sheet.cx);
        } else if width > 1000. {
            sheet.cx.simulate_keystrokes("ctrl-f");
        }
        sheet.cx.simulate_keystrokes("z y x m e n u");
        draw(&mut sheet.cx);
        sheet
            .view
            .read_with(&sheet.cx, |view, _| view.sheet.ranked.len())
    };
    assert!(
        found(2560., 1400., false) > 0,
        "the palette finds the menu row"
    );
    assert_eq!(
        found(2560., 1400., true),
        0,
        "the keyboard's search does not"
    );
}

/// Whether the keyboard's search is open, and whether the sheet is.
fn searching(sheet: &mut Open) -> (bool, bool) {
    let typing = sheet.view.read_with(&sheet.cx, |view, _| view.sheet.typing);
    (typing, open(sheet))
}

#[test]
fn narrow_windows_keep_the_search_and_edit_controls() {
    let mut sheet = opened(720., 540.);
    sheet.cx.simulate_keystrokes("ctrl-f r e n");
    draw(&mut sheet.cx);
    assert!(sheet.cx.debug_bounds("sheet-keyboard").is_none());
    assert!(sheet.cx.debug_bounds("sheet-action-rename").is_some());
    assert_eq!(searching(&mut sheet), (true, true));
    sheet.cx.simulate_keystrokes("escape");
    assert_eq!(searching(&mut sheet), (false, true));
    sheet.cx.simulate_keystrokes("escape");
    assert!(!open(&mut sheet));
}

#[test]
fn shrinking_below_the_keyboard_keeps_escape_in_search() {
    let mut sheet = opened(2560., 1400.);
    sheet.cx.simulate_keystrokes("ctrl-f");
    sheet
        .cx
        .simulate_resize(gpui::size(gpui::px(700.), gpui::px(480.)));
    draw(&mut sheet.cx);
    sheet.cx.simulate_keystrokes("escape");
    assert_eq!(searching(&mut sheet), (false, true));
}

#[test]
fn the_close_mark_closes_the_sheet() {
    for (width, height) in [(2560., 1400.), (700., 480.)] {
        let mut sheet = opened(width, height);
        let close = sheet.cx.debug_bounds("sheet-close").expect("a close mark");
        sheet
            .cx
            .simulate_click(close.center(), gpui::Modifiers::none());
        assert!(!open(&mut sheet), "{width}x{height}");
    }
}

#[test]
fn the_open_search_runs_nothing_until_a_row_is_picked_and_page_keys_keep_it_open() {
    let mut sheet = opened(2560., 1400.);
    sheet.cx.simulate_keystrokes("ctrl-f enter pagedown tab f5");
    assert_eq!(searching(&mut sheet), (true, true));
    let decided = sheet
        .view
        .read_with(&sheet.cx, |view, _| view.sheet.decided.clone());
    assert_eq!(decided, None, "Enter before a row is picked runs nothing");
    let chord = sheet.view.read_with(&sheet.cx, |view, _| view.sheet.chord);
    assert_eq!(chord, None, "F5 mid-search is not looked up");
    sheet.cx.simulate_keystrokes("down");
    let cursor = sheet.view.read_with(&sheet.cx, |view, _| {
        (view.sheet.cursor, view.sheet.chosen())
    });
    assert_eq!(cursor, (0, true), "the first Down picks the first row");
    sheet.cx.simulate_keystrokes("enter");
    let decided = sheet
        .view
        .read_with(&sheet.cx, |view, _| view.sheet.decided.clone());
    assert_eq!(decided, None, "a picked row is shown, never run");
    assert!(open(&mut sheet));
}

#[test]
fn a_dead_key_composes_nothing_until_the_search_is_open() {
    let mut sheet = opened(2560., 1400.);
    let composed = |sheet: &mut Open| {
        super::ime_tests::platform(&mut sheet.cx, |input| {
            input.replace_and_mark_text_in_range(None, "\u{b4}", None);
            input.replace_text_in_range(None, "\u{e9}");
        });
        draw(&mut sheet.cx);
        sheet
            .view
            .read_with(&sheet.cx, |view, _| view.sheet.query.clone())
    };
    // At rest the search field is unmounted, so the platform has nowhere to send composition.
    use gpui::PlatformWindow;
    let handle = sheet.cx.update(|window, _| window.window_handle());
    assert!(sheet
        .cx
        .cx
        .platform()
        .window(handle)
        .unwrap()
        .take_input_handler()
        .is_none());
    sheet.cx.simulate_keystrokes("ctrl-f");
    draw(&mut sheet.cx);
    assert_eq!(
        composed(&mut sheet),
        "\u{e9}",
        "the open search composes as it always did"
    );
}

#[test]
fn the_keyboards_results_read_under_the_rest_lists_group_headings() {
    let mut sheet = opened(2560., 1400.);
    sheet.cx.simulate_keystrokes("ctrl-f");
    sheet.cx.simulate_keystrokes("p a");
    draw(&mut sheet.cx);
    let (groups, heads, scroll, count) = sheet.view.update(&mut sheet.cx, |view, _| {
        let sheet = &mut view.sheet;
        let group = |row: &flea::ui_logic_settings_pages::sheet::Candidate| {
            flea::ui_logic_settings_pages::sheet_keyboard::group_of(&row.action)
        };
        let groups: Vec<_> = sheet.ranked.iter().map(group).collect();
        let heads: Vec<_> = (0..sheet.ranked.len())
            .filter_map(|index| sheet.result_head(index))
            .collect();
        let count = sheet.ranked.len();
        sheet.click(count - 1);
        sheet.reveal(250., super::sheet_view::EDIT_ROW);
        (groups, heads, sheet.scroll, count)
    });
    let mut distinct = groups.clone();
    distinct.dedup();
    let mut unique = distinct.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(
        distinct.len(),
        unique.len(),
        "each group's rows together: {groups:?}"
    );
    assert!(
        distinct.len() > 1,
        "\"pa\" finds rows in more than one group: {groups:?}"
    );
    assert_eq!(heads, distinct, "one heading per group, over its first row");
    // The last row is revealed below every heading above it.
    let headings = 24. + (heads.len() - 1) as f32 * 36.;
    assert_eq!(scroll, count as f32 * 28. + headings - 250.);
    sheet
        .view
        .update(&mut sheet.cx, |view, _| view.sheet.set_keyboard(None));
    let head = sheet
        .view
        .read_with(&sheet.cx, |view, _| view.sheet.result_head(0));
    assert_eq!(
        head, None,
        "the palette without a keyboard draws no headings"
    );
}

#[test]
fn the_best_match_leads_and_keys_the_rest_list_does_not_name_are_found_under_other() {
    let mut sheet = opened(2560., 1400.);
    sheet.cx.simulate_keystrokes("ctrl-f");
    sheet.cx.simulate_keystrokes("c u");
    draw(&mut sheet.cx);
    let first = |sheet: &mut Open| {
        sheet
            .view
            .read_with(&sheet.cx, |view, _| view.sheet.ranked[0].action.clone())
    };
    let grouped = first(&mut sheet);
    sheet
        .view
        .update(&mut sheet.cx, |view, _| view.sheet.set_keyboard(None));
    assert_eq!(
        grouped,
        first(&mut sheet),
        "the grouping keeps the ranker's best match first"
    );
    let mut sheet = opened(2560., 1400.);
    sheet.view.update(&mut sheet.cx, |view, _| {
        let keyboard = view.sheet.keyboard.as_mut().expect("a keyboard");
        let cap = keyboard.cap_of("j", Some("j")).expect("a J cap");
        keyboard
            .bound
            .push(flea::ui_logic_settings_pages::sheet_keyboard::Bound {
                cap,
                mask: flea::keys::CONTROL,
                action: "je93.checksums:sha256".into(),
                label: "Verify checksum".into(),
                user: true,
            });
    });
    sheet.cx.simulate_keystrokes("ctrl-f");
    sheet.cx.simulate_keystrokes("v e r i f");
    draw(&mut sheet.cx);
    let found = sheet.view.read_with(&sheet.cx, |view, _| {
        let sheet = &view.sheet;
        let at = sheet
            .ranked
            .iter()
            .position(|row| row.action == "je93.checksums:sha256");
        at.map(|at| (sheet.result_keys(at).to_owned(), sheet.result_head(at)))
    });
    assert_eq!(
        found,
        Some(("CTRL + J".to_owned(), Some(None))),
        "a plugin's key under OTHER"
    );
}

#[test]
fn over_a_keyboard_every_list_spells_its_keys_as_the_caps_read() {
    let mut sheet = opened(2560., 1400.);
    let copy = |sheet: &mut Open| {
        sheet.view.read_with(&sheet.cx, |view, _| {
            let row = view.sheet.rows.iter().find(|row| row.action == "copy");
            view.sheet.cap(&row.expect("a Copy row").keys).to_owned()
        })
    };
    assert_eq!(copy(&mut sheet), "Y / CTRL + C");
    sheet
        .view
        .update(&mut sheet.cx, |view, _| view.sheet.set_keyboard(None));
    assert_eq!(
        copy(&mut sheet),
        "y / ctrl-c",
        "without a keyboard the sheet spells as it always did"
    );
}

#[test]
fn shifted_symbol_and_physical_chord_find_the_same_shortcut_once() {
    let mut sheet = opened(1280., 800.);
    sheet.view.update(&mut sheet.cx, |view, _| {
        for (query, shown) in [("?", "?"), ("shift-/", "SHIFT + /")] {
            view.sheet.query_changed(query.into());
            let i = view
                .sheet
                .ranked
                .iter()
                .position(|row| row.action == "keymapSheet")
                .unwrap();
            assert_eq!(view.sheet.result_keys(i), shown);
        }
    });
}

#[test]
fn leaving_keyboard_search_returns_focus_from_results() {
    let mut sheet = opened(1280., 800.);
    // Repro 1: Ctrl+F -> Down (moves to results_focus) -> Escape -> Ctrl+F must focus the search field.
    sheet.cx.simulate_keystrokes("ctrl-f");
    draw(&mut sheet.cx);
    sheet.cx.simulate_keystrokes("down");
    draw(&mut sheet.cx);
    sheet.cx.update(|window, cx| {
        assert!(sheet.view.read(cx).results_focus.is_focused(window));
    });
    sheet.cx.simulate_keystrokes("escape");
    draw(&mut sheet.cx);
    sheet.cx.update(|window, cx| {
        let view = sheet.view.read(cx);
        assert!(view.focus.is_focused(window));
        assert!(!view.results_focus.is_focused(window));
    });
    sheet.cx.simulate_keystrokes("ctrl-f");
    draw(&mut sheet.cx);
    sheet.cx.update(|window, cx| {
        let view = sheet.view.read(cx);
        assert!(view.focus.is_focused(window));
        assert!(!view.results_focus.is_focused(window));
    });
    // Repro 2: Escape -> key lookup (renders held_rows) must keep focus on the sheet so Escape still closes.
    sheet.cx.simulate_keystrokes("down");
    draw(&mut sheet.cx);
    sheet.cx.simulate_keystrokes("escape");
    draw(&mut sheet.cx);
    sheet.cx.simulate_keystrokes("1");
    draw(&mut sheet.cx);
    sheet.cx.update(|window, cx| {
        assert!(sheet.view.read(cx).focus.is_focused(window));
    });
    sheet.cx.simulate_keystrokes("escape");
    draw(&mut sheet.cx);
    assert!(
        !open(&mut sheet),
        "escape must still close the sheet after held lookup"
    );
}
