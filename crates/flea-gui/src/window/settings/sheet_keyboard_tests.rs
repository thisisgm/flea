//! The sheet's keyboard built over the US fixture's samples with the live dispatcher: what a press would run, nothing more.
use super::Samples;
use crate::backend::Backend;
use crate::window::user_keys::test_fixture::samples;
use flea::keys::{CONTROL, SHIFT};
use flea::ui_logic_settings_pages::sheet_keyboard::SheetKeyboard;
use gpui::{AppContext, Capslock, Keystroke, Modifiers, TestAppContext};

fn built(
    cx: &mut TestAppContext,
    preset: &'static str,
    sampler: fn(Modifiers, Capslock) -> Samples,
) -> SheetKeyboard {
    let (backend, requests) = Backend::test_channel();
    std::mem::forget(requests);
    let shell = cx.new(|cx| crate::state::tests::shell_with(backend, cx));
    shell
        .read_with(cx, |shell, _| {
            shell.sheet_keyboard_from(preset, false, sampler)
        })
        .expect("the fixture samples a keymap")
}

fn action(keyboard: &SheetKeyboard, id: &str, mask: u8) -> Option<String> {
    let cap = keyboard.faces.iter().position(|face| face.cap.id == id)?;
    keyboard
        .bound
        .iter()
        .find(|bound| bound.cap == cap && bound.mask == mask)
        .map(|bound| bound.action.clone())
}

/// The fixture with `[` turned into a dead key, which types nothing alone, as \u{a8} and \u{b4} are on Swedish.
fn dead_bracket(held: Modifiers, caps: Capslock) -> Option<Vec<(Keystroke, Modifiers)>> {
    let mut samples = samples(held, caps)?;
    for (keystroke, _) in &mut samples {
        if keystroke.us_key.as_deref() == Some("[") || keystroke.us_key.as_deref() == Some("{") {
            keystroke.key_char = None;
        }
    }
    Some(samples)
}

#[gpui::test]
fn the_keyboard_reads_the_dispatchers_answer_for_each_chord(cx: &mut TestAppContext) {
    let keyboard = built(cx, "default", samples);
    assert_eq!(action(&keyboard, "AB03", CONTROL).as_deref(), Some("copy"));
    assert_eq!(
        action(&keyboard, "AB03", CONTROL | SHIFT).as_deref(),
        Some("copyPath")
    );
    assert_eq!(action(&keyboard, "FK02", 0).as_deref(), Some("rename"));
    assert_eq!(
        action(&keyboard, "AB10", SHIFT).as_deref(),
        Some("keymapSheet")
    );
    assert_eq!(action(&keyboard, "AC07", 0).as_deref(), Some("cursorDown"));
    let copy = keyboard
        .bound
        .iter()
        .find(|bound| bound.action == "copy")
        .unwrap();
    assert_eq!(copy.label, "Copy");
}

#[gpui::test]
fn a_us_group_draws_an_ansi_keyboard(cx: &mut TestAppContext) {
    let keyboard = built(cx, "default", samples);
    assert!(!keyboard.faces.iter().any(|face| face.cap.id == "LSGT"));
    assert_eq!(
        keyboard
            .faces
            .iter()
            .filter(|face| face.cap.id == "RTRN")
            .count(),
        1
    );
    let q = keyboard
        .faces
        .iter()
        .find(|face| face.cap.id == "AD01")
        .unwrap();
    assert_eq!(q.legend, "Q");
    let one = keyboard
        .faces
        .iter()
        .find(|face| face.cap.id == "AE01")
        .unwrap();
    assert_eq!((one.legend.as_str(), one.shifted.as_str()), ("1", "!"));
}

#[gpui::test]
fn a_vim_preset_marks_its_pair_arms(cx: &mut TestAppContext) {
    let keyboard = built(cx, "vim", samples);
    let pairs: Vec<_> = keyboard
        .bound
        .iter()
        .filter(|bound| bound.pair() && bound.mask == 0)
        .map(|bound| keyboard.faces[bound.cap].cap.id)
        .collect();
    assert!(pairs.contains(&"AC03"), "d d cuts: {pairs:?}");
}

#[gpui::test]
fn a_dead_key_binds_nothing_alone_or_with_shift(cx: &mut TestAppContext) {
    let live = built(cx, "default", samples);
    assert!(
        action(&live, "AD11", 0).is_some(),
        "the fixture's [ is bound"
    );
    let dead = built(cx, "default", dead_bracket);
    assert_eq!(action(&dead, "AD11", 0), None);
    assert_eq!(action(&dead, "AD11", SHIFT), None);
    let face = dead
        .faces
        .iter()
        .find(|face| face.cap.id == "AD11")
        .unwrap();
    assert!(face.legend.is_empty());
}

/// Every default listing action the window answers shows on the keyboard under at least one of its keys: none is lost
/// between table and board.
#[gpui::test]
fn every_default_listing_action_reaches_the_keyboard(cx: &mut TestAppContext) {
    let keyboard = built(cx, "default", with_navigation);
    let shown = |action: &str| {
        keyboard.bound.iter().any(|bound| {
            bound.action == action || flea::keys::action_group(&bound.action) == action
        })
    };
    let missing: Vec<&str> = flea::keys::PRESET_KEYS
        .iter()
        .chain(flea::keys::SHARED_KEYS)
        .filter(|binding| matches!(binding.preset, "all" | "default"))
        .filter(|binding| {
            binding
                .context
                .split(',')
                .any(|context| context == "listing")
        })
        .filter(|binding| binding.frontend != "tui")
        .filter(|binding| !shown(binding.action))
        .map(|binding| binding.keys)
        .collect();
    assert_eq!(missing, Vec::<&str>::new());
}

/// The fixture with the navigation keys a real keymap samples too.
fn with_navigation(held: Modifiers, caps: Capslock) -> Option<Vec<(Keystroke, Modifiers)>> {
    let mut samples = samples(held, caps)?;
    for key in [
        "left",
        "right",
        "up",
        "down",
        "delete",
        "home",
        "end",
        "pageup",
        "pagedown",
        "insert",
        "backspace",
    ] {
        samples.push((
            Keystroke {
                key: key.into(),
                modifiers: held,
                ..Default::default()
            },
            held,
        ));
    }
    Some(samples)
}

#[gpui::test]
fn the_users_own_key_is_marked_theirs_and_the_tables_keys_are_not(cx: &mut TestAppContext) {
    let (backend, _requests) = Backend::test_channel();
    let (shell, cx) = cx.add_window_view(|window, cx| {
        let mut shell = crate::state::tests::shell_with(backend, cx);
        shell.launch.settings.data = flea::uistate::from_file("{}");
        shell.user_keys.facts.keys =
            flea::keys::user::parse("[[ctrlshift]]\nkey = \"Y\"\naction = \"settings\"\n");
        let masks = shell
            .user_keys
            .facts
            .keys
            .bindings
            .iter()
            .flat_map(|binding| binding.required_modifiers());
        let layout = (cx.keyboard_layout().id(), shell.mirrored());
        shell.user_keys.layout.refresh(layout, masks, samples);
        shell.user_keys_changed(window, cx);
        shell
    });
    cx.run_until_parked();
    let keyboard = shell
        .read_with(&cx, |shell, _| {
            shell.sheet_keyboard_from("default", false, samples)
        })
        .expect("the fixture samples a keymap");
    let y = keyboard
        .faces
        .iter()
        .position(|face| face.cap.id == "AD06")
        .expect("a Y cap");
    let theirs = |bound: &&flea::ui_logic_settings_pages::sheet_keyboard::Bound| {
        bound.cap == y && bound.mask == CONTROL | SHIFT
    };
    let mine = keyboard
        .bound
        .iter()
        .find(theirs)
        .expect("Ctrl+Shift+Y is bound");
    assert_eq!((mine.action.as_str(), mine.user), ("settings", true));
    assert!(
        keyboard
            .bound
            .iter()
            .filter(|bound| !theirs(bound))
            .all(|bound| !bound.user),
        "every other key is the built-in tables'"
    );
    assert_eq!(action(&keyboard, "AB03", CONTROL).as_deref(), Some("copy"));
}

#[gpui::test]
fn every_bound_cap_has_a_visible_chord_in_its_layer(cx: &mut TestAppContext) {
    use crate::g2::settings_pages::{Sheet, Sources};
    use flea::ui_logic_settings_pages::sheet_keyboard::Look;
    let (backend, _requests) = Backend::test_channel();
    let shell = cx.new(|cx| crate::state::tests::shell_with(backend, cx));
    let catalog = shell.read_with(cx, |shell, _| shell.locale.catalog.clone());
    let mut sheet = Sheet::new("default", catalog, Sources::default());
    sheet.set_keyboard(Some(built(cx, "default", with_navigation)));
    for layer in [0, SHIFT, CONTROL, flea::keys::ALT] {
        sheet.toggle_layer(0);
        sheet.toggle_layer(layer);
        let board = sheet.keyboard.as_ref().unwrap();
        let rows = (0..sheet.ranked.len())
            .map(|i| sheet.result_keys(i))
            .collect::<Vec<_>>();
        if layer == 0 {
            assert!(rows.contains(&"SHIFT + /"));
            assert!(rows.contains(&"CTRL + = / CTRL + SHIFT + ="));
        }
        for (face, look) in board.faces.iter().zip(board.layer_looks(layer, None)) {
            if look != Look::Bound {
                continue;
            }
            let named = rows.iter().any(|row| {
                row.split(" / ").any(|chord| {
                    chord
                        .split(" + ")
                        .any(|part| part == face.legend || face.cap.id == "SPCE" && part == "SPACE")
                })
            });
            assert!(named, "{} in layer {layer}: {rows:?}", face.cap.id);
        }
        if layer == 0 || layer == CONTROL {
            for (action, want) in [
                ("pageDown", "CTRL + D / PGDN"),
                ("pageUp", "CTRL + U / PGUP"),
            ] {
                let index = sheet
                    .ranked
                    .iter()
                    .position(|row| row.action == action)
                    .unwrap();
                assert_eq!(sheet.result_keys(index), want);
            }
        }
    }
}
