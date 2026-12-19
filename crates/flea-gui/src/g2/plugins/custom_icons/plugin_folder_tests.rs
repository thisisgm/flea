//! A file-icons plugin's folder icon: it draws folders, never symlinks, and a folder's own custom icon wins.
use super::*;
use flea::{jsondoc, ui_logic_plugin_settings::file_icons::FileIcons};
use gpui::TestAppContext;

const FOLDER: &str = "/icons/Papirus/64x64/places/folder-red.svg";

fn install(cx: &mut App) {
    let answer = jsondoc::parse(&format!(
        r#"{{"op":"file-icons","icons":{{"inode/directory":"{FOLDER}","text/*":"text-x-generic"}}}}"#
    ))
    .expect("the answer parses");
    file_icons::install_for_test(
        FileIcons::from_answers([&answer]),
        "50:text/plain:*.txt\n",
        "",
        cx,
    );
}

#[gpui::test]
fn a_folder_takes_the_plugin_folder_and_a_symlink_keeps_its_mark(cx: &mut TestAppContext) {
    cx.update(|cx| {
        assert_eq!(
            file_icons::resolve_file("Docs", true, 0o040755, false, cx),
            None
        );
        install(cx);
        let resolve = file_icons::resolve_file;
        assert_eq!(
            resolve("Docs", true, 0o040755, false, cx).as_deref(),
            Some(FOLDER)
        );
        assert_eq!(
            resolve("notes.txt", false, 0o100644, false, cx).as_deref(),
            Some("text-x-generic")
        );
        assert_eq!(resolve("Linked", true, 0o120777, false, cx), None);
        assert_eq!(resolve("Linked", true, 0o040755, true, cx), None);
        assert_eq!(
            file_icons::resolve_mime(file_icons::DIRECTORY, cx).as_deref(),
            Some(FOLDER)
        );
        let mut frame = Frame::new(Some("/work"), cx);
        assert_eq!(
            frame
                .item("Docs", true, 0o040755, false, 0, false, cx)
                .as_deref(),
            Some(FOLDER)
        );
        assert_eq!(
            frame.item("Linked", true, 0o120777, true, 0, false, cx),
            None
        );
    });
}

#[gpui::test]
fn a_folder_custom_icon_wins_over_the_plugin_folder(cx: &mut TestAppContext) {
    cx.update(|cx| {
        install(cx);
        cx.default_global::<Service>().enabled = true;
        replace_overrides(
            Overrides::from([("/work/Docs".into(), "folder-music".into())]),
            cx,
        );
        let mut frame = Frame::new(Some("/work"), cx);
        assert_eq!(
            frame
                .item("Docs", true, 0o040755, false, 0, false, cx)
                .as_deref(),
            Some("folder-music"),
            "a folder's own icon comes first"
        );
        assert_eq!(
            frame
                .item("Other", true, 0o040755, false, 0, false, cx)
                .as_deref(),
            Some(FOLDER),
            "a folder without one takes the plugin's folder"
        );
    });
}
