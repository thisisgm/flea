use super::*;
use crate::{backend::Backend, state::tests::shell_with, window::root::Root};
use gpui::{AppContext, TestAppContext, VisualTestContext};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    time::{Duration, Instant},
};

pub(in crate::g2) struct Fixture(pub(in crate::g2) PathBuf);

impl Fixture {
    pub(in crate::g2) fn new() -> Self {
        let temp = std::env::temp_dir().canonicalize().unwrap();
        let home = flea::userfile::home().unwrap().canonicalize().unwrap();
        assert!(temp.is_absolute() && !temp.starts_with(home));
        let output = Command::new("mktemp")
            .arg("-d")
            .arg(temp.join("flea-change-icon.XXXXXXXX"))
            .output()
            .unwrap();
        assert!(output.status.success());
        let path = PathBuf::from(String::from_utf8(output.stdout).unwrap().trim());
        fs::write(path.join(".fixture"), "").unwrap();
        Self(path)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if self.0.is_absolute() && self.0.join(".fixture").is_file() {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

#[test]
fn context_menu_offers_change_icon_only_for_one_item() {
    use flea::ui_logic_context_menus::build::{listing_entries, Context};
    let mut context = Context {
        has_row: true,
        selection_count: 1,
        ..Default::default()
    };
    let offers_icon = |context: &Context| {
        listing_entries(context)
            .iter()
            .any(|entry| entry.action.as_ref() == "changeIcon")
    };
    assert!(offers_icon(&context));
    context.row_path_is_local = false;
    assert!(!offers_icon(&context));
    context.row_path_is_local = true;
    context.selection_count = 2;
    assert!(!offers_icon(&context));
    context.selection_count = 1;
    context.has_row = false;
    assert!(!offers_icon(&context));
}

fn wait(cx: &mut VisualTestContext, shell: &Entity<Shell>, open: bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        cx.run_until_parked();
        let ready = shell.read_with(cx, |shell, cx| {
            if open {
                shell
                    .change_icon
                    .as_ref()
                    .is_some_and(|card| card.read(cx).editable())
            } else {
                shell.change_icon.is_none()
            }
        });
        if ready {
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            return;
        }
        assert!(Instant::now() < deadline, "waiting for Change Icon");
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub(super) fn open(
    cx: &mut VisualTestContext,
    shell: &Entity<Shell>,
    path: &str,
    config: &std::path::Path,
) {
    // Serialize folder write-access probes on /tmp so parallel tests stay under MAX_WRITE_WORKERS.
    static OPEN_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = OPEN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_icon_editor(path.into(), Ok(config.into()), window, cx);
        });
    });
    wait(cx, shell, true);
    let (directory, field_bounds) = shell.read_with(cx, |shell, cx| {
        let card = shell.change_icon.as_ref().unwrap().read(cx);
        (card.directory, card.editor.drawn.borrow().bounds)
    });
    assert_eq!(directory, Some(false), "the local folder is writable");
    let bounds = field_bounds.expect("input field painted with non-zero bounds");
    assert!(
        f32::from(bounds.size.height) >= 20. && f32::from(bounds.size.width) >= 100.,
        "input field collapsed: {:?}",
        bounds.size
    );
}

#[gpui::test]
fn change_icon_keyboard_apply_enables_overrides_and_unchecked_reset_preserves_directory(
    cx: &mut TestAppContext,
) {
    keyboard_edits(cx, false);
}

#[gpui::test]
fn change_icon_keyboard_toggle_and_checked_reset_remove_directory_icon(cx: &mut TestAppContext) {
    keyboard_edits(cx, true);
}

pub(super) fn window_shell(cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
    let (backend, _receive) = Backend::test_lines();
    let (view, cx) = cx.add_window_view(|_, cx| Root {
        shell: cx.new(|cx| shell_with(backend, cx)),
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let shell = view.read_with(cx, |root, _| root.shell.clone());
    (shell, cx)
}

fn keyboard_edits(cx: &mut TestAppContext, checked: bool) {
    let root = Fixture::new();
    let config = root.0.join("config");
    let folder = root.0.join("Folder");
    let path = folder.to_str().unwrap();
    fs::create_dir(&folder).unwrap();
    let metadata = folder.join(".directory");
    let original = "[Desktop Entry]\nName=Folder\nIcon=foreign\n";
    fs::write(&metadata, original).unwrap();
    let (shell, cx) = window_shell(cx);
    open(cx, &shell, path, &config);

    // Reverse Tab once, then Tab back through the field to the first preset.
    cx.simulate_keystrokes("shift-tab tab tab space");
    let draft = shell.read_with(cx, |shell, cx| {
        shell.change_icon.as_ref().unwrap().read(cx).draft.clone()
    });
    assert_eq!(draft, "folder-code");
    cx.simulate_keystrokes("shift-tab shift-tab enter");
    wait(cx, &shell, false);
    assert!(shell.read_with(
        cx,
        |shell, _| flea::ui_logic_settings_pages::pages::is_true(
            &shell.launch.settings.data,
            &["display", "customIcons"],
        )
    ));
    assert_eq!(
        cx.update(|_, cx| custom_icons::saved_value(path, cx))
            .as_deref(),
        Some("folder-code")
    );
    assert_eq!(fs::read_to_string(&metadata).unwrap(), original);

    open(cx, &shell, path, &config);
    // Input, Apply, Cancel, Reset, then the checkbox, in reverse Tab order.
    cx.simulate_keystrokes("shift-tab shift-tab shift-tab shift-tab space");
    let checkbox = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, cx| {
            shell.change_icon.as_ref().unwrap().read(cx).directory
        })
    };
    assert_eq!(checkbox(cx), Some(true));
    if !checked {
        cx.simulate_keystrokes("enter");
        assert_eq!(checkbox(cx), Some(false));
    }
    cx.simulate_keystrokes("tab space");
    wait(cx, &shell, false);
    assert_eq!(cx.update(|_, cx| custom_icons::saved_value(path, cx)), None);
    assert_eq!(
        fs::read_to_string(metadata).unwrap(),
        if checked {
            "[Desktop Entry]\nName=Folder\n"
        } else {
            original
        }
    );
}

#[gpui::test]
fn change_icon_space_key_down_and_up_toggles_checkbox_once(cx: &mut TestAppContext) {
    let root = Fixture::new();
    let config = root.0.join("config");
    let folder = root.0.join("Folder");
    let path = folder.to_str().unwrap();
    fs::create_dir(&folder).unwrap();
    let (shell, cx) = window_shell(cx);
    open(cx, &shell, path, &config);
    // With an empty draft, Apply is omitted, so reverse Tab order is Cancel, Reset, Directory.
    cx.simulate_keystrokes("shift-tab shift-tab shift-tab");
    let focused = cx.update(|window, cx| {
        shell
            .read(cx)
            .change_icon
            .as_ref()
            .unwrap()
            .read(cx)
            .focus
            .at(keys::Stop::Directory)
            .is_focused(window)
    });
    assert!(focused, "Directory checkbox should be focused");
    let space = gpui::Keystroke::parse("space").unwrap();
    cx.simulate_event(gpui::KeyDownEvent {
        keystroke: space.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(gpui::KeyUpEvent { keystroke: space });
    cx.run_until_parked();
    let checkbox = shell.read_with(cx, |shell, cx| {
        shell.change_icon.as_ref().unwrap().read(cx).directory
    });
    assert_eq!(checkbox, Some(true));
}

#[test]
fn monochrome_accent_theme_uses_ring_width_on_focused_apply() {
    use crate::{g2::file_ops::palette::CardPalette, list::Palette, palette::Theme};
    use flea::ui_logic_file_ops::card;
    let base = Palette::inherited(&gpui::TextStyle::default(), Theme::default());
    let mut mono = CardPalette::from_list(&base, 0.);
    mono.accent_frame = mono.foreground;
    let rest = chrome::button_look(true, false, true, mono);
    let focused = chrome::button_look(true, true, true, mono);
    assert_eq!(rest.frame_width, card::BORDER);
    assert_eq!(focused.frame_width, card::RING);
    assert_eq!(focused.wash, card::Ink::Accent);
    let mut distinct = mono;
    distinct.accent_frame = mono.error_on_surface;
    assert_ne!(distinct.accent_frame, distinct.foreground);
    let distinct_focused = chrome::button_look(true, true, true, distinct);
    assert_eq!(distinct_focused.frame_width, card::BORDER);
    assert_eq!(distinct_focused.frame, card::Ink::Foreground);
    let disabled = chrome::button_look(false, false, false, mono);
    assert!(disabled.alpha < 1.);
}
