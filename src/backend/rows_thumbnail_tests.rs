use super::tests::dbs;
use super::*;

#[test]
fn only_a_row_with_a_declared_thumbnailer_can_be_thumbnailed() {
    let mut l = Listing::new();
    l.push("photo.jpg", false);
    l.push("notes.txt", false);
    // Real st_mode values, because the flag now reads the file type out of the mode.
    let metas = vec![
        Meta {
            ino: None,
            birth: None,
            size: 1,
            mtime: 2,
            mode: 33188,
            target_is_dir: false,
            target: String::new(),
            dev: 0,
            watch: None,
        },
        Meta {
            ino: None,
            birth: None,
            size: 4,
            mtime: 5,
            mode: 33188,
            target_is_dir: false,
            target: String::new(),
            dev: 0,
            watch: None,
        },
    ];
    let (mime, icons, aliases, thumbs, mut kinds) = dbs();
    let s = rows_line(
        std::path::Path::new("/nonexistent"),
        &l,
        &metas,
        crate::backend::rows::Window { start: 0, ms: 0.0 },
        crate::backend::rows::Services {
            mime: &mime,
            icons: &icons,
            aliases: &aliases,
            thumbs: &thumbs,
            kinds: &mut kinds,
        },
    );
    assert!(s.contains(
        r#""n":"photo.jpg","d":false,"s":1,"m":2,"b":null,"p":33188,"i":"image-x-generic","t":true"#
    ));
    assert!(s.contains(
        r#""n":"notes.txt","d":false,"s":4,"m":5,"b":null,"p":33188,"i":"text-x-generic","t":false"#
    ));
}

#[test]
fn only_a_thumbnailable_appimage_row_carries_the_a_flag() {
    let mut l = Listing::new();
    for name in ["app.AppImage", "setup.exe", "photo.jpg", "sub"] {
        l.push(name, name == "sub");
    }
    let aliases = Aliases::from_str("");
    // The exe has a third-party thumbnailer and the same generic icon, which is the row Images mode must keep as a mark.
    let exe = "[Thumbnailer Entry]\nTryExec=/bin/sh\nExec=/bin/sh %i %o\nMimeType=application/x-ms-dos-executable;\n";
    let thumbs =
        Thumbnailers::from_entries(&[("e.thumbnailer".to_string(), exe.to_string())], &aliases)
            .with_appimage_route(
                &aliases,
                Some(crate::backend::thumbspec::AppImagePrograms::fixture()),
            );
    let mime = Db::from_str("50:application/vnd.appimage:*.AppImage\n50:application/x-ms-dos-executable:*.exe\n50:image/jpeg:*.jpg\n");
    let icons = Names::from_str("application/vnd.appimage:application-x-executable\napplication/x-ms-dos-executable:application-x-executable\n");
    let mut kinds = Kinds::from_pairs(&[]);
    let metas: Vec<Meta> = [33188, 33188, 33188, 16877]
        .iter()
        .map(|&mode| Meta {
            ino: None,
            birth: None,
            size: 1,
            mtime: 2,
            mode,
            target_is_dir: false,
            target: String::new(),
            dev: 0,
            watch: None,
        })
        .collect();
    let s = rows_line(
        std::path::Path::new("/nonexistent"),
        &l,
        &metas,
        crate::backend::rows::Window { start: 0, ms: 0.0 },
        crate::backend::rows::Services {
            mime: &mime,
            icons: &icons,
            aliases: &aliases,
            thumbs: &thumbs,
            kinds: &mut kinds,
        },
    );
    let rows: Vec<&str> = s.split("},{").collect();
    assert!(
        rows[0].contains(r#""i":"application-x-executable","t":true"#)
            && rows[0].contains(r#""a":true"#),
        "{}",
        rows[0]
    );
    assert!(
        rows[1].contains(r#""i":"application-x-executable","t":true"#),
        "the exe lost its thumbnailer: {}",
        rows[1]
    );
    assert!(
        !rows[1].contains(r#""a""#),
        "an exe carried the AppImage flag: {}",
        rows[1]
    );
    assert!(!rows[2].contains(r#""a""#) && !rows[3].contains(r#""a""#));
    // No route and no thumbnailer for the type, so the row is not thumbnailable and carries no flag.
    let bare = Thumbnailers::from_entries(&[], &aliases);
    let s = rows_line(
        std::path::Path::new("/nonexistent"),
        &l,
        &metas,
        crate::backend::rows::Window { start: 0, ms: 0.0 },
        crate::backend::rows::Services {
            mime: &mime,
            icons: &icons,
            aliases: &aliases,
            thumbs: &bare,
            kinds: &mut kinds,
        },
    );
    assert!(!s.contains(r#""a":true"#), "{}", s);
}

#[test]
fn a_special_file_is_never_offered_as_thumbnailable() {
    let mut l = Listing::new();
    l.push("photo.jpg", false);
    let (mime, icons, aliases, thumbs, mut kinds) = dbs();
    // A fifo, a socket, a character device and a vanished row, all carrying a name a thumbnailer declares.
    for mode in [0o010644, 0o140644, 0o020644, 0] {
        let metas = vec![Meta {
            ino: None,
            birth: None,
            size: 1,
            mtime: 2,
            mode,
            target_is_dir: false,
            target: String::new(),
            dev: 0,
            watch: None,
        }];
        let s = rows_line(
            std::path::Path::new("/nonexistent"),
            &l,
            &metas,
            crate::backend::rows::Window { start: 0, ms: 0.0 },
            crate::backend::rows::Services {
                mime: &mime,
                icons: &icons,
                aliases: &aliases,
                thumbs: &thumbs,
                kinds: &mut kinds,
            },
        );
        assert!(
            s.contains(r#""i":"image-x-generic","t":false"#),
            "mode {:o} was offered",
            mode
        );
    }
    // The symlink is true, because the request path stats the target before it queues anything.
    let metas = vec![Meta {
        ino: None,
        birth: None,
        size: 1,
        mtime: 2,
        mode: 0o120777,
        target_is_dir: false,
        target: String::new(),
        dev: 0,
        watch: None,
    }];
    let s = rows_line(
        std::path::Path::new("/nonexistent"),
        &l,
        &metas,
        crate::backend::rows::Window { start: 0, ms: 0.0 },
        crate::backend::rows::Services {
            mime: &mime,
            icons: &icons,
            aliases: &aliases,
            thumbs: &thumbs,
            kinds: &mut kinds,
        },
    );
    assert!(s.contains(r#""i":"image-x-generic","t":true"#));
}

#[test]
fn model3d_rows_advertise_all_native_thumbnail_formats() {
    for (name, expected) in [
        ("part.stl", true),
        ("part.OBJ", true),
        ("part.ply", true),
        ("part.amf", true),
        ("part.3MF", true),
        ("part.GCO", true),
        ("part.bgcode", true),
        ("part.glb", true),
        ("part.gltf", true),
        ("part.gcode", true),
        ("part.g", false),
    ] {
        let mut listing = Listing::new();
        listing.push(name, false);
        let meta = [Meta {
            ino: None,
            birth: None,
            size: 1,
            mtime: 2,
            mode: 0o100644,
            target_is_dir: false,
            target: String::new(),
            dev: 0,
            watch: None,
        }];
        let (mime, icons, aliases, thumbs, mut kinds) = dbs();
        let line = rows_line_in(
            Path::new("/nonexistent"),
            "",
            &listing,
            &meta,
            crate::backend::rows::Window { start: 0, ms: 0. },
            crate::backend::rows::Services {
                mime: &mime,
                icons: &icons,
                aliases: &aliases,
                thumbs: &thumbs,
                kinds: &mut kinds,
            },
        );
        let line = crate::jsondoc::parse(&line).unwrap();
        let rows = line.get("rows").unwrap().as_array().unwrap();
        assert_eq!(
            rows[0].get("t").and_then(crate::jsondoc::Json::as_bool),
            Some(expected),
            "{name}"
        );
        assert!(crate::backend::model3d::supported(name).is_some());
    }
}

#[test]
fn photo_rows_stay_thumbnailable_with_no_thumbnailer_installed() {
    let aliases = Aliases::from_str("");
    let bare = Thumbnailers::from_entries(&[], &aliases);
    let mime = Db::from_str(
        "50:image/jpeg:*.jpg\n50:image/jpeg:*.jpeg\n50:image/png:*.png\n50:image/tiff:*.tiff\n",
    );
    let icons = Names::from_str("");
    let mut kinds = Kinds::from_pairs(&[]);
    for (name, expected) in [
        ("photo.jpg", true),
        ("photo.JPEG", true),
        ("photo.png", true),
        ("photo.cr2", true),
        ("photo.NEF", true),
        ("photo.arw", true),
        ("photo.dng", true),
        ("photo.iiq", false),
        ("photo.tiff", false),
    ] {
        let mut listing = Listing::new();
        listing.push(name, false);
        let meta = [Meta {
            ino: None,
            birth: None,
            size: 1,
            mtime: 2,
            mode: 0o100644,
            target_is_dir: false,
            target: String::new(),
            dev: 0,
            watch: None,
        }];
        let line = rows_line_in(
            Path::new("/nonexistent"),
            "",
            &listing,
            &meta,
            crate::backend::rows::Window { start: 0, ms: 0. },
            crate::backend::rows::Services {
                mime: &mime,
                icons: &icons,
                aliases: &aliases,
                thumbs: &bare,
                kinds: &mut kinds,
            },
        );
        let offered = format!(r#""t":{expected},"#);
        assert!(line.contains(&offered), "{name}: {line}");
    }
}
