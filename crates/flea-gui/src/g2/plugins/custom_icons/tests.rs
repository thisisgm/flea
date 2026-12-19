use super::*;
use gpui::{AppContext, TestAppContext};

#[gpui::test]
fn default_settings_schedule_no_file_or_folder_probes(cx: &mut TestAppContext) {
    let (backend, _) = crate::backend::Backend::test_lines();
    cx.update(|cx| {
        let shell = cx.new(|cx| crate::state::tests::shell_with(backend, cx));
        shell.update(cx, |shell, cx| {
            shell.launch.settings.data = flea::uischema::defaults();
            sync(&shell.launch.settings.data, cx);
        });
        let mut frame = Frame::new(Some("/work"), cx);
        for dir in [false, true] {
            let row = RowFacts {
                name: "example".into(),
                dir,
                ..RowFacts::default()
            };
            assert_eq!(frame.row(Some(&row), false, cx), None);
        }
        assert!(frame.folder_paths.is_empty());
        assert!(frame.wanted.is_empty());
        assert_eq!(frame.path.capacity(), 0);
        let service = cx.global::<Service>();
        assert!(!service.loading_overrides && !service.loading_catalog);
        assert!(service.folders.idle());
    });
}

#[gpui::test]
fn builtin_file_rows_start_no_background_jobs_and_explicit_icons_win_over_thumbnails(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        cx.default_global::<Service>().enabled = true;
        let mut frame = Frame::new(Some("/work"), cx);
        let row = RowFacts {
            name: "movie.mp4".into(),
            mode: 0o100644,
            ..RowFacts::default()
        };
        for _ in 0..100_000 {
            assert_eq!(frame.row(Some(&row), false, cx), None);
        }
        assert!(frame.wanted.is_empty());
        assert_eq!(frame.path.capacity(), 0);

        replace_overrides(
            Overrides::from([("/work/movie.mp4".into(), "star".into())]),
            cx,
        );
        let mut frame = Frame::new(Some("/work"), cx);
        assert_eq!(frame.row(Some(&row), true, cx).as_deref(), Some("star"));
        let symlink = RowFacts {
            mode: 0o120777,
            ..row
        };
        assert_eq!(
            frame.row(Some(&symlink), false, cx).as_deref(),
            Some("star")
        );
    });
}

#[gpui::test]
fn system_icons_fall_back_to_mime_generic_and_keep_the_symlink_mark(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let service = cx.default_global::<Service>();
        service.catalog = Some(Arc::new(Catalog {
            packs: Arc::default(),
            db: Arc::new(Db::from_str("50:video/mp4:*.mp4")),
            aliases: Arc::new(Aliases::from_sources([])),
            options: Arc::default(),
        }));
        sync(
            &flea::uistate::from_file(r#"{"display":{"iconPack":"system"}}"#),
            cx,
        );
        let mut frame = Frame::new(Some("/work"), cx);
        assert_eq!(
            frame
                .item("movie.mp4", false, 0, false, 0, false, cx)
                .as_deref(),
            Some("\0theme\0\0video/mp4")
        );
        assert_eq!(frame.item("movie.mp4", false, 0, false, 0, true, cx), None);
        assert_eq!(frame.item("movie.mp4", false, 0, true, 0, false, cx), None);
        assert_eq!(
            frame
                .item("Folder", true, 0, false, 0, false, cx)
                .as_deref(),
            Some("\0theme\0\0folder")
        );
    });
}

#[gpui::test]
fn pack_names_and_folder_patterns_resolve_in_the_visible_frame(cx: &mut TestAppContext) {
    use crate::g2::change_icon::tests::Fixture;
    use std::fs;

    let fixture = Fixture::new();
    let root = fixture.0.join("icons/work");
    fs::create_dir_all(&root).unwrap();
    for asset in [
        "name.svg",
        "extension.svg",
        "mime.svg",
        "exact.svg",
        "glob.svg",
        "folder.svg",
    ] {
        fs::write(root.join(asset), []).unwrap();
    }
    fs::write(
        root.join("pack.toml"),
        r#"name = "Work"
[names]
".gitignore" = "name.svg"
LICENSE = "name.svg"
"Cargo.lock" = "name.svg"
[extensions]
lock = "extension.svg"
[mime]
"application/json" = "mime.svg"
[folders]
default = "folder.svg"
Agent-Local = "exact.svg"
"agent-*" = "glob.svg"
"#,
    )
    .unwrap();
    let aliases = Arc::new(Aliases::from_sources([]));
    let packs = disk::discover(&fixture.0, &aliases);
    cx.update(|cx| {
        cx.default_global::<Service>().catalog = Some(Arc::new(Catalog {
            packs: packs.into(),
            db: Arc::new(Db::from_str("50:application/json:*.json")),
            aliases,
            options: Arc::default(),
        }));
        sync(
            &flea::uistate::from_file(r#"{"display":{"iconPack":"work"}}"#),
            cx,
        );
        let mut frame = Frame::new(Some("/work"), cx);
        for (name, dir, asset) in [
            (".gitignore", false, "name.svg"),
            ("LICENSE", false, "name.svg"),
            ("cargo.lock", false, "name.svg"),
            ("Other.lock", false, "extension.svg"),
            ("Other.json", false, "mime.svg"),
            ("AGENT-LOCAL", true, "exact.svg"),
            ("AGENT-BETA", true, "glob.svg"),
            ("Other", true, "folder.svg"),
        ] {
            let expected = format!("\0pack\0{}\0{}", root.display(), root.join(asset).display());
            assert_eq!(
                frame.item(name, dir, 0, false, 0, false, cx).as_deref(),
                Some(expected.as_str()),
                "{name}"
            );
        }
        assert_eq!(frame.item("Cargo.lock", false, 0, false, 0, true, cx), None);
        assert!(frame.folder_paths.is_empty());
        assert_eq!(frame.path.capacity(), 0);
    });
}
