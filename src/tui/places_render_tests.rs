use super::*;
use crate::jsondoc::{self, Json};
use crate::tui::{
    actions,
    input::{Decoder, Key, Pointer},
    keymap::Map,
    model::Model,
    render::{
        self,
        cards::tests::PALETTE,
        frame_tests::{grid, model},
    },
    theme::{Depth, Theme},
    wire::{self, text},
};
use std::path::PathBuf;
use std::time::Duration;

fn rich_settings_and_snap() -> (Json, Snapshot) {
    let settings = jsondoc::parse(
        r#"{"places":{"favourites":[{"label":"Workspace","path":"~/Workspace"},{"label":"日本語フォルダ","path":"/srv/media/long/nested/directory/name"},{"label":"Remote","path":"smb://server/share"}]}}"#,
    )
    .unwrap();
    let snap = Snapshot {
        home: Some(PathBuf::from("/home/gm")),
        user_dirs: "XDG_DOWNLOAD_DIR=\"$HOME/Downloads\"\nXDG_DOCUMENTS_DIR=\"$HOME/Documents\"\n"
            .into(),
        mountinfo: "22 1 254:0 / / rw - ext4 /dev/vda1 rw\n41 22 254:16 / /data rw - ext4 /dev/vdb1 rw\n55 22 0:42 / /mnt/nas rw - cifs //nas/share rw\n"
            .into(),
        fstab: "//nas/share /mnt/nas cifs defaults 0 0\n".into(),
        lsblk: r#"{"blockdevices":[{"name":"vda","path":"/dev/vda","label":"RootDisk","mountpoints":["/"],"fsroots":["/"],"rm":false,"ro":false,"tran":"virtio","size":64000000000,"type":"disk","model":"OS","fstype":"ext4"},{"name":"vdb1","path":"/dev/vdb1","label":"DataVol","mountpoints":["/data"],"fsroots":["/"],"rm":false,"ro":false,"tran":"virtio","size":128000000000,"type":"part","fstype":"ext4"}]}"#
            .into(),
        ..Snapshot::default()
    };
    (settings, snap)
}

#[test]
fn renders_cleanly_across_16_color_256_color_truecolor_and_no_color() {
    let (settings, snap) = rich_settings_and_snap();
    let map = Map::load();
    for depth in [
        Depth::Sixteen,
        Depth::Indexed,
        Depth::Truecolor,
        Depth::Mono,
    ] {
        let theme = Theme::with_depth(PALETTE, depth);
        let mut m = model();
        open_with_snapshot(&mut m, settings.clone(), snap.clone());
        let frame = render::frame(&m, &theme, &map, 90, 26, Duration::ZERO);
        assert!(frame.contains("Places"), "{depth:?}: missing title");
        assert!(frame.contains("Home"), "{depth:?}: missing Home");
        assert!(frame.contains("Downloads"), "{depth:?}: missing Downloads");
        assert!(frame.contains("Trash"), "{depth:?}: missing Trash");
        assert!(frame.contains("Workspace"), "{depth:?}: missing favorite");
        assert!(frame.contains("DataVol"), "{depth:?}: missing device");
        assert!(frame.contains("nas"), "{depth:?}: missing network share");
        match depth {
            Depth::Sixteen | Depth::Mono => {
                assert!(
                    frame.contains("\x1b[7m"),
                    "{depth:?}: cursor row uses reverse video"
                );
            }
            Depth::Indexed => {
                assert!(
                    frame.contains("\x1b[48;5;") || frame.contains("\x1b[38;5;"),
                    "256-color emits indexed ANSI codes"
                );
                assert!(frame.contains("▎"), "256-color draws accent bar on cursor");
            }
            Depth::Truecolor => {
                assert!(
                    frame.contains("\x1b[38;2;"),
                    "truecolor emits 24-bit ANSI codes"
                );
                assert!(frame.contains("▎"), "truecolor draws accent bar on cursor");
            }
        }
    }
}

#[test]
fn narrow_and_tiny_terminals_render_and_scroll_without_panic() {
    let (settings, snap) = rich_settings_and_snap();
    let map = Map::load();
    for depth in [Depth::Sixteen, Depth::Indexed] {
        let theme = Theme::with_depth(PALETTE, depth);
        for (cols, lines) in [(8, 4), (12, 6), (20, 8), (28, 10), (40, 14), (80, 24)] {
            let mut m = model();
            m.columns = cols;
            m.resize_body(render::body_height(lines));
            open_with_snapshot(&mut m, settings.clone(), snap.clone());
            let rows = grid(
                &render::frame(&m, &theme, &map, cols, lines, Duration::ZERO),
                cols,
                lines,
            );
            assert_eq!(rows.len(), lines);
            // Step down to the bottom and back up, rendering each frame without panic.
            let (mut wire, reader) = wire::echo_wire();
            for _ in 0..12 {
                actions::key(
                    &mut m,
                    &crate::tui::input::Key::named("Down", ""),
                    &map,
                    &mut wire,
                )
                .unwrap();
                let _ = render::frame(&m, &theme, &map, cols, lines, Duration::ZERO);
            }
            for _ in 0..12 {
                actions::key(
                    &mut m,
                    &crate::tui::input::Key::named("Up", ""),
                    &map,
                    &mut wire,
                )
                .unwrap();
                let _ = render::frame(&m, &theme, &map, cols, lines, Duration::ZERO);
            }
            wire::finish(wire, reader);
        }
    }
}

#[test]
fn pty_byte_sequence_opens_navigates_cancels_and_activates_places() {
    let (settings, snap) = rich_settings_and_snap();
    let map = Map::load();
    let theme = Theme::with_depth(PALETTE, Depth::Indexed);
    let (mut wire, reader) = wire::echo_wire();
    let mut m = Model::new(PathBuf::from("/listing"), &settings);
    m.columns = 80;
    m.resize_body(render::body_height(24));
    m.open(m.path.clone(), &mut wire).unwrap();
    m.receive(
        jsondoc::parse(r#"{"t":"listed","n":2}"#).unwrap(),
        &mut wire,
    )
    .unwrap();
    m.receive(
        jsondoc::parse(r#"{"t":"rows","start":0,"rows":[{"n":"one","d":true},{"n":"two"}]}"#)
            .unwrap(),
        &mut wire,
    )
    .unwrap();
    m.cursor = 1;

    let mut decoder = Decoder::default();
    // Press Ctrl+B (\x02) -> opens Places overlay.
    for key in decoder.feed(b"\x02", true) {
        actions::key(&mut m, &key, &map, &mut wire).unwrap();
    }
    assert!(m.places.is_open());
    // Replace live probe snapshot with deterministic snapshot for assertion.
    open_with_snapshot(&mut m, settings.clone(), snap.clone());
    let opened_frame = render::frame(&m, &theme, &map, 80, 24, Duration::ZERO);
    assert!(opened_frame.contains("Places"));
    assert!(opened_frame.contains("Workspace"));

    // Press Down (\x1b[B), j, then Esc (\x1b) -> closes with cursor untouched at 1.
    for bytes in [b"\x1b[B".as_slice(), b"j", b"\x1b"] {
        for key in decoder.feed(bytes, true) {
            actions::key(&mut m, &key, &map, &mut wire).unwrap();
        }
    }
    assert!(!m.places.is_open());
    assert_eq!(m.cursor, 1);

    // Press 'b' -> opens again, move down to Workspace, press Enter (\r).
    for key in decoder.feed(b"b", true) {
        actions::key(&mut m, &key, &map, &mut wire).unwrap();
    }
    assert!(m.places.is_open());
    open_with_snapshot(&mut m, settings, snap);
    let target_idx = m
        .places
        .picker()
        .unwrap()
        .entries
        .iter()
        .position(|e| e.label == "Workspace")
        .unwrap();
    let start = m.places.picker().unwrap().cursor;
    for _ in start..target_idx {
        for key in decoder.feed(b"\x1b[B", true) {
            actions::key(&mut m, &key, &map, &mut wire).unwrap();
        }
    }
    for key in decoder.feed(b"\r", true) {
        actions::key(&mut m, &key, &map, &mut wire).unwrap();
    }
    assert!(!m.places.is_open());
    assert_eq!(
        m.pending.as_deref(),
        Some(std::path::Path::new("/home/gm/Workspace"))
    );
    wire.send(vec![("c", wire::word("fence"))]).unwrap();
    let mut saw_workspace = false;
    while let Ok(Ok(val)) = wire.events.recv_timeout(Duration::from_secs(5)) {
        if text(&val, "c") == "fence" {
            break;
        }
        if text(&val, "c") == "list" && text(&val, "path") == "/home/gm/Workspace" {
            saw_workspace = true;
        }
    }
    assert!(
        saw_workspace,
        "Enter on Workspace sends list for /home/gm/Workspace"
    );
    wire::finish(wire, reader);
}

fn open_listing(wire: &mut wire::Wire, settings: &Json) -> Model {
    let mut m = Model::new(PathBuf::from("/listing"), settings);
    m.open(m.path.clone(), wire).unwrap();
    m.receive(jsondoc::parse(r#"{"t":"listed","n":3}"#).unwrap(), wire)
        .unwrap();
    m.receive(
        jsondoc::parse(r#"{"t":"rows","start":0,"rows":[{"n":"a","d":true},{"n":"b"},{"n":"c"}]}"#)
            .unwrap(),
        wire,
    )
    .unwrap();
    m
}

#[test]
fn preselects_matching_place_handles_pointer_and_refuses_unavailable_targets() {
    let settings = jsondoc::parse(
        r#"{"places":{"favourites":[{"label":"Remote","path":"smb://nas/share"},{"label":"Broken","path":"bad/rel"}]}}"#,
    )
    .unwrap();
    let map = Map::load();
    let (mut wire, reader) = wire::echo_wire();
    let mut m = open_listing(&mut wire, &settings);
    m.path = PathBuf::from("/home/gm/Downloads/sub");
    open_with_snapshot(&mut m, settings.clone(), rich_settings_and_snap().1);
    let chosen = &m.places.picker().unwrap().entries[m.places.picker().unwrap().cursor];
    assert_eq!(chosen.label_key, "places.row.downloads");

    // Pointer click outside closes without moving cursor.
    m.cursor = 2;
    let outside = Key {
        name: String::new(),
        text: String::new(),
        mods: String::new(),
        pointer: Some(Pointer {
            button: 0,
            x: 1,
            y: 1,
            released: false,
            motion: false,
        }),
    };
    actions::key(&mut m, &outside, &map, &mut wire).unwrap();
    assert!(!m.places.is_open());
    assert_eq!(m.cursor, 2);

    // Activating unmounted Network and Invalid favorites sets clean error text without panicking.
    for (label, expected_err) in [("Remote", "network"), ("Broken", "Could not open Broken")] {
        open_with_snapshot(&mut m, settings.clone(), rich_settings_and_snap().1);
        let idx = m
            .places
            .picker()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.label == label)
            .unwrap();
        m.places.open.as_mut().unwrap().cursor = idx;
        m.error.clear();
        actions::key(&mut m, &Key::named("Return", ""), &map, &mut wire).unwrap();
        assert!(!m.places.is_open());
        assert!(
            m.error.contains(expected_err),
            "{label}: unexpected error {:?}",
            m.error
        );
    }
    wire::finish(wire, reader);
}

fn card_row_text(m: &Model, rows: &[String], needle: &str) -> String {
    let c = draw::card(m, m.places.picker().unwrap());
    let row = rows.iter().find(|r| r.contains(needle)).expect(needle);
    row.chars().skip(c.left()).take(c.content()).collect()
}

#[test]
fn short_detail_aligns_right_and_keeps_long_label_untruncated() {
    let long_label = "VeryLongFavoriteWorkspaceNameForAlignment";
    let settings = jsondoc::parse(&format!(
        r#"{{"places":{{"favourites":[{{"label":"{long_label}","path":"/data"}}]}}}}"#
    ))
    .unwrap();
    let (_, snap) = rich_settings_and_snap();
    let map = Map::load();
    let theme = Theme::with_depth(PALETTE, Depth::Truecolor);
    let mut m = model();
    m.columns = 90;
    m.resize_body(render::body_height(26));
    m.font_marks = true;
    open_with_snapshot(&mut m, settings, snap);
    let rows = grid(
        &render::frame(&m, &theme, &map, 90, 26, Duration::ZERO),
        90,
        26,
    );

    let home = card_row_text(&m, &rows, "Home");
    assert!(
        home.ends_with("~ "),
        "Home detail '~' must sit flush at right margin: {home:?}"
    );
    let fav = card_row_text(&m, &rows, long_label);
    assert!(
        fav.contains(long_label),
        "long label must not be truncated: {fav:?}"
    );
    assert!(
        fav.ends_with("/data "),
        "short detail must sit flush at right margin: {fav:?}"
    );
}

#[test]
fn rtl_aligns_trash_and_detail_rows_right_with_glyph_gap() {
    let fixture = crate::backend::testdir::TestDir::new("places-rtl");
    for directory in ["catalog/ar", "omarchy/default/i18n"] {
        std::fs::create_dir_all(fixture.join(directory)).unwrap();
    }
    std::fs::write(
        fixture.join("catalog/ar/flea.json"),
        r#"{"places.heading.places":"الأماكن","places.row.home":"الرئيسية","places.row.trash":"المهملات","card.esc":"Esc"}"#,
    )
    .unwrap();
    std::fs::write(
        fixture.join("omarchy/default/i18n/locales.json"),
        include_str!("../i18n/fixtures/locales.json"),
    )
    .unwrap();
    std::fs::write(fixture.join("language"), "ar\n").unwrap();

    let mut m = model();
    m.i18n = crate::i18n::I18n::load(crate::i18n::Paths {
        omarchy: fixture.join("omarchy"),
        language_file: fixture.join("language"),
        catalogs: vec![fixture.join("catalog")],
    });
    m.prompts.i18n = m.i18n.clone();
    m.columns = 90;
    m.resize_body(render::body_height(26));
    m.font_marks = true;
    let settings =
        jsondoc::parse(r#"{"places":{"favourites":[],"showDevices":false,"showNetwork":false}}"#)
            .unwrap();
    let snap = Snapshot {
        home: Some(PathBuf::from("/home/gm")),
        ..Snapshot::default()
    };
    open_with_snapshot(&mut m, settings, snap);

    let theme = Theme::with_depth(PALETTE, Depth::Truecolor);
    let raw = render::frame(&m, &theme, &Map::load(), 90, 26, Duration::ZERO);
    let visual = crate::tui::cells::visual::frame(&raw);
    let rows = grid(&visual, 90, 26);

    let trash = card_row_text(&m, &rows, "\u{ea81}");
    let lead = trash.chars().take_while(|c| *c == ' ').count();
    let trail = trash.chars().rev().take_while(|c| *c == ' ').count();
    assert!(
        lead > trail + 8,
        "RTL Trash row must be right-aligned: {trash:?}"
    );
    assert!(
        trash.ends_with(" \u{ea81} "),
        "RTL Trash row needs space before glyph and right alignment: {trash:?}"
    );

    let home = card_row_text(&m, &rows, "\u{eb06}");
    assert!(
        home.starts_with(" ~ "),
        "RTL Home detail '~' sits at left inner margin: {home:?}"
    );
    assert!(
        home.contains(" \u{eb06}"),
        "RTL Home row needs space before glyph: {home:?}"
    );
}
