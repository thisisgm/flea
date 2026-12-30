//! Loop 4 modal backtab, non-Latin shortcuts, and rename/filter editing tests.
use crate::{
    g2::{
        archive_flash,
        device_rail::{
            keys as unlock_keys,
            unlock::{Card as UnlockCard, Part},
        },
        open_with_properties::keys::{key_of as ow_key_of, Key as OwKey},
        print_convert::{
            host::OutputView,
            model::{Action as OutAction, Focus as OutFocus},
        },
        settings_pages::{
            panel::{Panel, Side},
            seams::{Facts, MemoryStore},
        },
    },
    path::entry::{Entry, Kind as EntryKind},
    state::Shell,
    window::dispatch::test_shell::{land, open_root, row},
};
use flea::ui_logic_print_convert::{
    output::Kind as OutKind,
    selection::{Selection, Source},
};
use gpui::{Entity, KeyDownEvent, Keystroke, Modifiers, TestAppContext, VisualTestContext};
use std::sync::Arc;

fn press(
    key: &str,
    typed: Option<&str>,
    us: Option<&str>,
    modifiers: Modifiers,
    is_held: bool,
) -> KeyDownEvent {
    KeyDownEvent {
        keystroke: Keystroke {
            key: key.into(),
            key_char: typed.map(Into::into),
            us_key: us.map(Into::into),
            is_keypad: false,
            modifiers,
        },
        is_held,
        prefer_character_input: false,
    }
}

fn ready(cx: &mut TestAppContext) -> (Entity<Shell>, VisualTestContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(
        &shell,
        &mut cx,
        "/files",
        vec![row("alpha.txt", false), row("beta.txt", false)],
        1,
    );
    (shell, cx)
}

#[test]
fn backtab_and_modified_keys_across_modal_key_handlers() {
    let shift = Modifiers {
        shift: true,
        ..Default::default()
    };
    // open_with_properties: backtab, return, kp_enter, held guards, plain modifier guard.
    assert_eq!(
        ow_key_of(&press("backtab", None, None, shift, false)),
        Some(OwKey::Backtab)
    );
    assert_eq!(
        ow_key_of(&press("backtab", None, None, Modifiers::none(), false)),
        Some(OwKey::Backtab)
    );
    assert_eq!(
        ow_key_of(&press("return", None, None, Modifiers::none(), false)),
        Some(OwKey::Enter)
    );
    assert_eq!(
        ow_key_of(&press("kp_enter", None, None, Modifiers::none(), false)),
        Some(OwKey::Enter)
    );
    assert_eq!(
        ow_key_of(&press("enter", None, None, shift, false)),
        Some(OwKey::Enter)
    );
    assert_eq!(
        ow_key_of(&press("return", None, None, Modifiers::none(), true)),
        None
    );
    assert_eq!(
        ow_key_of(&press("kp_enter", None, None, Modifiers::none(), true)),
        None
    );
    assert_eq!(
        ow_key_of(&press("enter", None, None, Modifiers::control(), false)),
        None
    );
    assert_eq!(
        ow_key_of(&press("left", None, None, Modifiers::alt(), false)),
        None
    );

    // archive_flash: backtab and modifier guard.
    assert_eq!(
        archive_flash::keys::key_of(&press("backtab", None, None, shift, false)),
        Some(archive_flash::keys::Key::Backtab)
    );
    assert_eq!(
        archive_flash::keys::key_of(&press("left", None, None, Modifiers::alt(), false)),
        None
    );

    // device_rail unlock card: backtab and kp_enter.
    let mut card = UnlockCard::default();
    card.focus = Some(Part::Unlock);
    let uk = |name, held| unlock_keys::Key {
        name,
        text: None,
        shift: false,
        plain: true,
        held,
    };
    assert_eq!(
        unlock_keys::act(&card, uk("backtab", false)),
        unlock_keys::Act::Tab { back: true }
    );
    assert_eq!(
        unlock_keys::act(&card, uk("kp_enter", false)),
        unlock_keys::Act::Submit
    );
    assert_eq!(
        unlock_keys::act(&card, uk("kp_enter", true)),
        unlock_keys::Act::Ignore
    );

    // Settings panel: backtab toggles rail/pane and non-Latin Russian keys navigate.
    let mut panel = Panel::new(
        Box::new(MemoryStore::new(flea::jsondoc::Json::Obj(Vec::new()))),
        Facts::default(),
        Arc::new(crate::test_catalogs::english()),
    );
    panel.side = Side::Pane;
    panel.key("backtab", "", true);
    assert_eq!(panel.side, Side::Rail);
    panel.key("backtab", "", true);
    assert_eq!(panel.side, Side::Pane);
    let ru_slash = press("/", Some("."), Some("/"), Modifiers::none(), false);
    let (k, t) = panel.key_input(&ru_slash, Modifiers::none(), false);
    panel.key(&k, &t, false);
    assert!(
        panel.query.is_some(),
        "Russian physical / must open Settings search"
    );
}

#[gpui::test]
fn print_convert_handles_xkb_backtab(cx: &mut TestAppContext) {
    let (view, mut visual) = cx.add_window_view(|window, cx| {
        window.activate_window();
        let p =
            crate::list::Palette::inherited(&window.text_style(), crate::palette::Theme::default());
        OutputView::new(
            Arc::new(crate::test_catalogs::english()),
            crate::g2::file_ops::palette::CardPalette::from_list(&p, 8.),
            cx,
        )
    });
    visual.simulate_resize(gpui::size(gpui::px(1000.), gpui::px(800.)));
    view.update_in(&mut visual, |view, window, cx| {
        let selection = Selection {
            generation: 11,
            menu: 4,
            files: ["a.png", "b.png"]
                .iter()
                .map(|name| Source {
                    path: format!("/fixture/{name}"),
                    kind: OutKind::Image,
                })
                .collect(),
        };
        assert!(view.open(OutAction::Combine, selection, window, cx));
        view.model.focus = Some(OutFocus::Submit);
    });
    let before = view.read_with(&visual, |v, _| v.model.focus);
    let _ = visual.update(|window, cx| {
        window.dispatch_event(
            gpui::PlatformInput::KeyDown(press("backtab", None, None, Modifiers::none(), false)),
            cx,
        )
    });
    assert_ne!(
        view.read_with(&visual, |v, _| v.model.focus),
        before,
        "backtab must step backward"
    );
}

#[gpui::test]
fn chrome_backtab_leaves_toolbar_and_run_card_reads_nonlatin_h_l(cx: &mut TestAppContext) {
    let (shell, mut cx) = ready(cx);
    // Focus toolbar chrome; backtab must return false so focus ring can step backward.
    shell.update_in(&mut cx, |s, window, cx| {
        s.enter_chrome(true, window, cx);
        let handled = s.chrome_key(
            &press("backtab", None, None, Modifiers::none(), false),
            window,
            cx,
        );
        assert!(!handled, "backtab must not be trapped in toolbar chrome");
    });

    // Run card starts on rightmost button (Terminal): Russian physical 'h' moves left, 'l' moves back right.
    let ask = r#"{"ask":"run","kind":"script","size":21,"handlerId":"","handlerName":"","dev":"8","ino":"9","mtimeS":1,"mtimeNs":2,"target":"/files/run.sh"}"#;
    shell.update(&mut cx, |s, cx| {
        s.open_run_card(0, "/files/run.sh".into(), ask.into(), false, cx);
    });
    let start = shell.read_with(&cx, |s, _| s.run_card.as_ref().unwrap().card.focus);
    shell.update_in(&mut cx, |s, window, cx| {
        s.run_card_key(
            &press("h", Some("р"), Some("h"), Modifiers::none(), false),
            window,
            cx,
        );
    });
    assert_ne!(
        shell.read_with(&cx, |s, _| s.run_card.as_ref().unwrap().card.focus),
        start
    );
    shell.update_in(&mut cx, |s, window, cx| {
        s.run_card_key(
            &press("l", Some("д"), Some("l"), Modifiers::none(), false),
            window,
            cx,
        );
    });
    assert_eq!(
        shell.read_with(&cx, |s, _| s.run_card.as_ref().unwrap().card.focus),
        start
    );
}

#[gpui::test]
fn rename_ime_ctrl_z_ctrl_shift_z_word_erase_and_stalled_ctrl_q(cx: &mut TestAppContext) {
    let (shell, mut cx) = ready(cx);
    // Entry::control_erase removes words without leaking password boundaries.
    let mut entry = Entry::default();
    entry.kind = EntryKind::Text;
    entry.begin("alpha beta gamma");
    entry.move_to(entry.text.len());
    assert!(entry.control_erase("backspace", Modifiers::control()));
    assert_eq!(entry.text, "alpha beta ");
    entry.move_to(0);
    assert!(entry.control_erase("delete", Modifiers::control()));
    assert_eq!(entry.text, " beta ");

    // Start inline rename on row 0.
    shell.update_in(&mut cx, |s, window, cx| {
        s.key(
            &press("f2", None, None, Modifiers::none(), false),
            window,
            cx,
        );
    });
    cx.run_until_parked();
    shell.update_in(&mut cx, |s, window, cx| {
        let edit = s.rename.edit.as_mut().expect("rename open");
        edit.entry.select_all();
        edit.entry.replace(None, "draft one");
        edit.entry.replace_and_mark(None, "あ", None);
        // Ctrl+Z during IME composition must not clear marked text or undo.
        s.rename_key(
            &press("z", None, Some("z"), Modifiers::control(), false),
            window,
            cx,
        );
        let edit = s.rename.edit.as_ref().unwrap();
        assert!(edit.entry.marked.is_some());
        assert_eq!(edit.entry.text, "draft oneあ");
        // Commit composition, then Ctrl+Shift+Z must not undo.
        let edit = s.rename.edit.as_mut().unwrap();
        edit.entry.replace(None, " two");
        let ctrl_shift = Modifiers {
            control: true,
            shift: true,
            ..Default::default()
        };
        s.rename_key(&press("z", None, Some("z"), ctrl_shift, false), window, cx);
        assert_eq!(s.rename.edit.as_ref().unwrap().entry.text, "draft one two");
        // Ctrl+Backspace removes last word.
        s.rename_key(
            &press("backspace", None, None, Modifiers::control(), false),
            window,
            cx,
        );
        assert_eq!(s.rename.edit.as_ref().unwrap().entry.text, "draft one ");
        // Pending rename lets Ctrl+Q pass through rename_key.
        s.rename.edit.as_mut().unwrap().pending = Some("/files/draft one ".into());
        let consumed = s.rename_key(
            &press("q", None, Some("q"), Modifiers::control(), false),
            window,
            cx,
        );
        assert!(
            !consumed,
            "stalled pending rename must let Ctrl+Q close the window"
        );
    });
}

#[gpui::test]
fn filter_copies_cuts_selected_text_and_moves_erases_by_word(cx: &mut TestAppContext) {
    let (shell, mut cx) = ready(cx);
    shell.update_in(&mut cx, |s, window, cx| {
        s.key(
            &press("/", Some("/"), Some("/"), Modifiers::none(), false),
            window,
            cx,
        );
        s.filter_update(0, |filter, pane| filter.typed("alpha beta", pane), cx);
        // Ctrl+Left moves to start of "beta" (offset 6).
        assert!(s.filter_entry_key(&press("left", None, None, Modifiers::control(), false), cx));
        assert_eq!(
            s.panes[0]
                .as_ref()
                .unwrap()
                .filter
                .owner
                .entry
                .borrow()
                .cursor(),
            6
        );
        // Select "beta" (6..10) and Ctrl+C copies it; Ctrl+X cuts it.
        s.panes[0]
            .as_ref()
            .unwrap()
            .filter
            .owner
            .entry
            .borrow_mut()
            .select_to(10);
        assert!(s.filter_entry_key(
            &press("c", None, Some("c"), Modifiers::control(), false),
            cx
        ));
        assert_eq!(
            cx.read_clipboard(gpui::ClipboardKind::Standard)
                .and_then(|i| i.text())
                .as_deref(),
            Some("beta")
        );
        assert!(s.filter_entry_key(
            &press("x", None, Some("x"), Modifiers::control(), false),
            cx
        ));
        assert_eq!(
            s.panes[0]
                .as_ref()
                .unwrap()
                .filter
                .owner
                .entry
                .borrow()
                .text,
            "alpha "
        );
        // Ctrl+Backspace removes "alpha ".
        assert!(s.filter_entry_key(
            &press("backspace", None, None, Modifiers::control(), false),
            cx
        ));
        assert_eq!(
            s.panes[0]
                .as_ref()
                .unwrap()
                .filter
                .owner
                .entry
                .borrow()
                .text,
            ""
        );
    });
}
