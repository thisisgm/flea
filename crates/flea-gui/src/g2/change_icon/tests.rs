use super::*;
use crate::{backend::Backend, state::tests::shell_with, window::root::Root};
use gpui::{AppContext, TestAppContext};
use std::{
    fs,
    path::PathBuf,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("flea-change-icon-{}-{nonce}", std::process::id()));
        fs::create_dir(&path).unwrap();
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
    context.selection_count = 2;
    assert!(!offers_icon(&context));
    context.selection_count = 1;
    context.has_row = false;
    assert!(!offers_icon(&context));
}

#[gpui::test]
fn change_icon_modal_applies_resets_and_updates_the_shared_override(cx: &mut TestAppContext) {
    let root = Fixture::new();
    let config = root.0.join("config");
    let folder = root.0.join("Folder");
    let path = folder.to_str().unwrap().to_owned();
    fs::create_dir(&folder).unwrap();
    fs::write(
        folder.join(".directory"),
        "[Desktop Entry]\nName=Folder\nIcon=folder\n",
    )
    .unwrap();
    let (backend, _receive) = Backend::test_lines();
    let handle = cx.add_window(|window, cx| {
        let shell = cx.new(|cx| shell_with(backend, cx));
        shell.update(cx, |shell, cx| {
            shell.open_icon_editor(path.clone(), Ok(config.clone()), window, cx);
        });
        Root { shell }
    });
    let wait = |cx: &mut TestAppContext, need_card: bool| {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            let ready = handle
                .update(cx, |root, _, cx| {
                    let card = root.shell.read(cx).change_icon.as_ref();
                    if need_card {
                        card.is_some_and(|card| card.read(cx).editable())
                    } else {
                        card.is_none()
                    }
                })
                .unwrap();
            if ready {
                return;
            }
            assert!(Instant::now() < deadline, "Change Icon operation timed out");
            std::thread::yield_now();
        }
    };
    wait(cx, true);
    handle
        .update(cx, |root, window, cx| {
            let card = root.shell.read(cx).change_icon.clone().unwrap();
            card.update(cx, |card, cx| {
                assert_eq!(card.directory, Some(true));
                card.directory = Some(false);
                card.draft = "star".into();
                card.save(false, window, cx);
            });
        })
        .unwrap();
    wait(cx, false);
    assert_eq!(
        cx.read(|cx| custom_icons::saved_value(&path, cx))
            .as_deref(),
        Some("star")
    );
    assert!(fs::read_to_string(folder.join(".directory"))
        .unwrap()
        .contains("Icon=folder"));
    handle
        .update(cx, |root, window, cx| {
            root.shell.update(cx, |shell, cx| {
                shell.open_icon_editor(path.clone(), Ok(config.clone()), window, cx)
            });
        })
        .unwrap();
    wait(cx, true);
    handle
        .update(cx, |root, window, cx| {
            let card = root.shell.read(cx).change_icon.clone().unwrap();
            card.update(cx, |card, cx| card.save(true, window, cx));
        })
        .unwrap();
    wait(cx, false);
    assert_eq!(cx.read(|cx| custom_icons::saved_value(&path, cx)), None);
    assert_eq!(
        fs::read_to_string(folder.join(".directory")).unwrap(),
        "[Desktop Entry]\nName=Folder\n"
    );
}
