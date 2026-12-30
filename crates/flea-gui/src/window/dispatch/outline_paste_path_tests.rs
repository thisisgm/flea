//! A paste over an outline still reads its own offer: a path opens from any row, and an image lands only in the folder shown.
use super::super::super::test_shell::{open, open_root_at, sent, set_cursor, status};
use super::super::reply;
use super::outline_paste_guard_tests::{nameless, names_a};
use super::{outline, outline_at, png, stop, CHILD, NESTED, PNG};
use crate::state::Shell;
use crate::window::user_keys_tests::{cleanup, scratch};
use flea::json::field_str;
use flea::ui_logic_context_menus::build::listing_entries;
use flea::ui_logic_file_clipboard::{dest_changed, image_hash};
use gpui::{ClipboardItem, Entity, TestAppContext, VisualTestContext};
use std::time::{Duration, Instant};

fn told(shell: &Entity<Shell>, cx: &mut VisualTestContext, clip: &str) {
    let line = format!(r#"{{"t":"clip","op":"changed","clip":"{clip}","paths":[],"token":""}}"#);
    reply(shell, cx, &line);
    sent();
}

// The path is checked on a real thread, whose answer wakes the executor from outside.
fn settle(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        cx.run_until_parked();
        if shell.read_with(cx, |shell, _| shell.user_keys.goto.idle()) {
            return sent();
        }
        assert!(Instant::now() < deadline, "the paste was not answered");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[track_caller]
fn opens(shell: &Entity<Shell>, cx: &mut VisualTestContext, text: &str, folder: &str) {
    cx.update(|_, cx| {
        cx.write_clipboard(
            gpui::ClipboardKind::Standard,
            ClipboardItem::new_string(text.into()),
        )
    });
    cx.simulate_keystrokes("ctrl-v");
    opened(shell, cx, text, folder);
}

// The row menu offers Paste for the same path, and its pick opens it too.
#[track_caller]
fn picks(shell: &Entity<Shell>, cx: &mut VisualTestContext, text: &str, folder: &str) {
    cx.update(|window, cx| {
        cx.write_clipboard(
            gpui::ClipboardKind::Standard,
            ClipboardItem::new_string(text.into()),
        );
        shell.update(cx, |shell, cx| {
            shell.open_menu(0, Some(CHILD), (40., 40.), window, cx);
            let entries = listing_entries(&shell.menu.context);
            let paste = entries.iter().find(|entry| entry.action == "paste");
            assert!(!paste.expect("the row menu has it").disabled);
            let capture = shell.menu.captured.clone().expect("the menu opened");
            sent();
            assert!(shell.clipboard_menu(&capture, "paste", "", &[], window, cx));
        })
    });
    opened(shell, cx, text, folder);
}

#[track_caller]
fn opened(shell: &Entity<Shell>, cx: &mut VisualTestContext, text: &str, folder: &str) {
    let lines = settle(shell, cx);
    assert!(!lines.iter().any(|line| line.contains("dest")), "{lines:?}");
    let place = shell.read_with(cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().pane.place().to_owned()
    });
    assert_eq!(place, folder, "{text:?}");
    stop(shell, cx);
}

#[gpui::test]
fn outline_paste_of_a_path_opens_it_and_never_writes_into_the_open_folder(cx: &mut TestAppContext) {
    cx.scheduler().allow_parking();
    let root = scratch();
    let base = root.to_str().unwrap();
    let nested = format!("{base}/A");
    std::fs::create_dir(&nested).unwrap();
    std::fs::write(format!("{nested}/child.txt"), "x").unwrap();
    for clip in ["none", "text"] {
        for cursor in [0, NESTED, CHILD] {
            // Copy As Relative Path writes A/child.txt here, so it is read from the listed folder too.
            for text in [nested.as_str(), "A", "A/child.txt"] {
                let (shell, mut cx) = open_root_at(cx, base);
                outline_at(&shell, &mut cx, base, 0);
                told(&shell, &mut cx, clip);
                set_cursor(&shell, &mut cx, cursor);
                opens(&shell, &mut cx, text, &nested);
            }
        }
    }
    // A folder with no identity, and a row not read yet, take no file but keep no path from opening.
    let (shell, mut vcx) = nameless(cx);
    told(&shell, &mut vcx, "text");
    opens(&shell, &mut vcx, &nested, &nested);
    let (shell, mut vcx) = nameless(cx);
    told(&shell, &mut vcx, "text");
    picks(&shell, &mut vcx, &nested, &nested);
    let (shell, mut vcx) = open(cx, "default");
    outline(&shell, &mut vcx, 5000);
    told(&shell, &mut vcx, "text");
    set_cursor(&shell, &mut vcx, 4000);
    opens(&shell, &mut vcx, &nested, &nested);
    cleanup(&root);
}

#[gpui::test]
fn outline_paste_of_an_image_names_the_open_folder_and_the_png(cx: &mut TestAppContext) {
    // Whether the watch had named the image or not, the offer's own bytes do.
    for clip in ["image", "none"] {
        let (shell, mut vcx) = open(cx, "default");
        outline(&shell, &mut vcx, 0);
        png(&mut vcx);
        told(&shell, &mut vcx, clip);
        set_cursor(&shell, &mut vcx, CHILD);
        vcx.simulate_keystrokes("ctrl-v");
        let lines = settle(&shell, &mut vcx);
        let line = lines.iter().find(|line| names_a(line, "pasteimage"));
        let line = line.unwrap_or_else(|| panic!("{clip}: {lines:?}"));
        assert_eq!(field_str(line, "sha256"), Some(image_hash(PNG)), "{clip}");
        stop(&shell, &mut vcx);

        let (shell, mut vcx) = nameless(cx);
        png(&mut vcx);
        told(&shell, &mut vcx, clip);
        vcx.simulate_keystrokes("ctrl-v");
        let lines = settle(&shell, &mut vcx);
        assert!(!lines.iter().any(|line| line.contains("dest")), "{lines:?}");
        let changed = shell.read_with(&vcx, |shell, _| dest_changed(&shell.locale.catalog));
        assert_eq!(status(&shell, &mut vcx), changed, "{clip}");
        stop(&shell, &mut vcx);
    }
}
