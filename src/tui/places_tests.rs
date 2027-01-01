use super::*;
use crate::jsondoc::{self, Json};
use crate::tui::{
    actions,
    input::Key,
    keymap::Map,
    model::Model,
    wire::{self, text},
};
use flea::bytename::{self, ExactText as _};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;

fn drain(wire: &mut wire::Wire) -> Vec<Json> {
    wire.send(vec![("c", wire::word("fence"))]).unwrap();
    let mut out = Vec::new();
    loop {
        let value = wire
            .events
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap()
            .unwrap();
        if text(&value, "c") == "fence" {
            return out;
        }
        out.push(value);
    }
}

fn listing(wire: &mut wire::Wire, preset: &str, settings: &Json) -> Model {
    let mut m = Model::new(PathBuf::from("/listing"), settings);
    m.preset = preset.into();
    m.open(m.path.clone(), wire).unwrap();
    drain(wire);
    m.receive(jsondoc::parse(r#"{"t":"listed","n":3}"#).unwrap(), wire)
        .unwrap();
    drain(wire);
    m.receive(
        jsondoc::parse(
            r#"{"t":"rows","start":0,"rows":[{"n":"alpha","d":true},{"n":"beta","d":false},{"n":"gamma","d":true}]}"#,
        )
        .unwrap(),
        wire,
    )
    .unwrap();
    drain(wire);
    m
}

fn sample_snapshot() -> Snapshot {
    Snapshot {
        home: Some(PathBuf::from("/home/alice")),
        user_dirs: "XDG_DOWNLOAD_DIR=\"$HOME/Downloads\"\nXDG_DOCUMENTS_DIR=\"$HOME/Documents\"\n"
            .into(),
        bookmarks: "smb://nas.local/media Media\n".into(),
        mountinfo: concat!(
            "22 1 254:0 / / rw - ext4 /dev/vda1 rw\n",
            "41 22 254:16 / /data rw - ext4 /dev/vdb1 rw\n",
            "55 22 0:42 / /mnt/nas rw - cifs //nas.local/media rw\n",
        )
        .into(),
        fstab: "//nas.local/media /mnt/nas cifs defaults,x-gvfs-name=Studio%20NAS 0 0\n".into(),
        lsblk: r#"{"blockdevices":[{"name":"vda","path":"/dev/vda","label":"System","mountpoints":["/"],"fsroots":["/"],"rm":false,"ro":false,"tran":"virtio","size":64000000000,"type":"disk","model":"OS","fstype":"ext4"},{"name":"vdb1","path":"/dev/vdb1","label":"WorkDrive","mountpoints":["/data"],"fsroots":["/"],"rm":false,"ro":false,"tran":"virtio","size":128000000000,"type":"part","fstype":"ext4"},{"name":"vdc1","path":"/dev/vdc1","label":"ColdBackup","mountpoints":[null],"fsroots":[null],"rm":false,"ro":false,"tran":"usb","size":500000000000,"type":"part","fstype":"ext4"}]}"#
            .into(),
        gio: String::new(),
        ..Snapshot::default()
    }
}

#[test]
fn collects_shared_gui_favorites_places_network_and_mounted_devices() {
    let settings = jsondoc::parse(
        r#"{"places":{"favourites":[{"label":"Projects","path":"~/Projects"},{"label":"Archive","path":"/srv/archive"},{"label":"Broken","path":"relative/bad"}]}}"#,
    )
    .unwrap();
    let entries = sources::collect(&to_lib_json(&settings), &sample_snapshot());
    let sections: Vec<Section> = entries.iter().map(|e| e.section).collect();
    assert!(sections.contains(&Section::Places));
    assert!(sections.contains(&Section::Favorites));
    assert!(sections.contains(&Section::Network));
    assert!(sections.contains(&Section::Devices));

    assert!(entries.iter().any(
        |e| e.label_key == "places.row.home" && e.target == Target::Path("/home/alice".into())
    ));
    assert!(entries.iter().any(|e| {
        e.label_key == "places.row.downloads"
            && e.target == Target::Path("/home/alice/Downloads".into())
    }));
    assert!(entries
        .iter()
        .any(|e| e.label_key == "places.row.trash" && e.target == Target::Trash));
    assert!(entries.iter().any(|e| {
        e.section == Section::Favorites
            && e.label == "Projects"
            && e.target == Target::Path("/home/alice/Projects".into())
            && e.detail == "~/Projects"
    }));
    assert!(entries.iter().any(|e| {
        e.section == Section::Favorites
            && e.label == "Archive"
            && e.target == Target::Path("/srv/archive".into())
    }));
    assert!(entries.iter().any(|e| {
        e.section == Section::Favorites
            && e.label == "Broken"
            && matches!(
                e.target,
                Target::Invalid {
                    reason: RecordError::NotAPlace,
                    ..
                }
            )
    }));
    assert!(entries.iter().any(|e| {
        e.section == Section::Network
            && e.label == "Studio NAS"
            && e.target == Target::Path("/mnt/nas".into())
    }));
    assert!(entries.iter().any(|e| {
        e.section == Section::Devices
            && e.label == "WorkDrive"
            && e.target == Target::Path("/data".into())
    }));
    assert!(
        !entries.iter().any(|e| e.label == "ColdBackup"),
        "unmounted devices stay out of mounted Devices"
    );
}

#[test]
fn empty_favorites_missing_user_dirs_and_no_devices_never_panic() {
    let settings = jsondoc::parse(r#"{"places":{"favourites":[]}}"#).unwrap();
    let snap = Snapshot {
        home: Some(PathBuf::from("/home/minimal")),
        ..Snapshot::default()
    };
    let entries = sources::collect(&to_lib_json(&settings), &snap);
    assert!(entries.iter().any(|e| e.label_key == "places.row.home"));
    assert!(entries
        .iter()
        .any(|e| e.label_key == "places.row.downloads"));
    assert!(entries.iter().any(|e| e.label_key == "places.row.trash"));
    assert!(!entries.iter().any(|e| e.section == Section::Favorites));
    assert!(!entries.iter().any(|e| e.section == Section::Network));
    assert!(!entries.iter().any(|e| e.section == Section::Devices));

    // Completely empty snapshot (no HOME, Trash hidden, no favorites/devices) stays panic-free.
    let empty_settings = jsondoc::parse(
        r#"{"places":{"favourites":[],"showHome":false,"showTrash":false,"showNetwork":false,"showDevices":false}}"#,
    )
    .unwrap();
    let (mut wire, reader) = wire::echo_wire();
    let mut m = listing(&mut wire, "default", &empty_settings);
    open_with_snapshot(&mut m, empty_settings, Snapshot::default());
    let map = Map::load();
    for k in [
        Key::named("Down", ""),
        Key::named("Up", ""),
        Key::character('j', ""),
        Key::character('k', ""),
        Key::named("Return", ""),
    ] {
        actions::key(&mut m, &k, &map, &mut wire).unwrap();
    }
    assert!(!m.places.is_open());
    wire::finish(wire, reader);
}

#[test]
fn raw_bytename_paths_round_trip_safely_without_leaking_nul_tails() {
    let raw_home = PathBuf::from(OsStr::from_bytes(b"/home/u\xff"));
    let raw_fav = PathBuf::from(OsStr::from_bytes(b"/srv/col\xfe/sub"));
    let raw_mount = PathBuf::from(OsStr::from_bytes(b"/mnt/usb\xfd"));
    let fav_text = bytename::path_text(&raw_fav);
    let settings = Json::Obj(vec![(
        "places".into(),
        Json::Obj(vec![(
            "favourites".into(),
            Json::Arr(vec![
                Json::Obj(vec![
                    ("label".into(), Json::Str("RawFav".into())),
                    ("path".into(), Json::Str(fav_text.into_owned())),
                ]),
                Json::Obj(vec![
                    ("label".into(), Json::Str("UriFav".into())),
                    ("path".into(), Json::Str("file:///tmp/dir%ff".into())),
                ]),
                Json::Obj(vec![
                    ("label".into(), Json::Str("Forged".into())),
                    ("path".into(), Json::Str("/srv/bad\0ff".into())),
                ]),
            ]),
        )]),
    )]);
    let snap = Snapshot {
        home: Some(raw_home.clone()),
        mountinfo: "42 1 8:1 / /mnt/usb\\375 rw - ext4 /dev/sdb1 rw\n".into(),
        ..Snapshot::default()
    };
    let entries = sources::collect(&to_lib_json(&settings), &snap);
    let fav = entries.iter().find(|e| e.label == "RawFav").unwrap();
    assert_eq!(fav.target, Target::Path(raw_fav.clone()));
    assert!(!fav.detail.contains('\0'));

    let uri_fav = entries.iter().find(|e| e.label == "UriFav").unwrap();
    assert_eq!(
        uri_fav.target,
        Target::Path(PathBuf::from(OsStr::from_bytes(b"/tmp/dir\xff")))
    );
    assert!(!uri_fav.detail.contains('\0'));

    let forged = entries.iter().find(|e| e.label == "Forged").unwrap();
    assert!(matches!(forged.target, Target::Invalid { .. }));

    let dev = entries
        .iter()
        .find(|e| e.section == Section::Devices && e.target == Target::Path(raw_mount.clone()))
        .expect("raw non-utf8 mountpoint preserved");
    assert!(!dev.label.contains('\0') && !dev.detail.contains('\0'));

    // Activating RawFav sends its exact raw path over the backend wire.
    let (mut wire, reader) = wire::echo_wire();
    let mut m = listing(&mut wire, "default", &settings);
    open_with_snapshot(&mut m, settings, snap);
    let idx = m
        .places
        .picker()
        .unwrap()
        .entries
        .iter()
        .position(|e| e.label == "RawFav")
        .unwrap();
    m.places.open.as_mut().unwrap().cursor = idx;
    actions::key(&mut m, &Key::named("Return", ""), &Map::load(), &mut wire).unwrap();
    let sent = drain(&mut wire);
    let list_req = sent.iter().find(|v| text(v, "c") == "list").unwrap();
    assert_eq!(text(list_req, "path"), raw_fav.exact_text());
    wire::finish(wire, reader);
}

#[test]
fn keyboard_navigation_opens_place_and_esc_closes_without_moving_cursor() {
    let settings =
        jsondoc::parse(r#"{"places":{"favourites":[{"label":"Work","path":"/srv/work"}]}}"#)
            .unwrap();
    let map = Map::load();
    let (mut wire, reader) = wire::echo_wire();
    let mut m = listing(&mut wire, "default", &settings);
    m.cursor = 2;
    m.selected.insert(1);
    let before = (m.cursor, m.top, m.selected.clone(), m.path.clone());

    open_with_snapshot(&mut m, settings.clone(), sample_snapshot());
    assert!(m.places.is_open());
    actions::key(&mut m, &Key::named("Down", ""), &map, &mut wire).unwrap();
    actions::key(&mut m, &Key::character('j', ""), &map, &mut wire).unwrap();
    actions::key(&mut m, &Key::character('k', ""), &map, &mut wire).unwrap();
    actions::key(&mut m, &Key::named("Up", ""), &map, &mut wire).unwrap();
    actions::key(&mut m, &Key::named("Escape", ""), &map, &mut wire).unwrap();
    assert!(!m.places.is_open());
    assert_eq!(
        (m.cursor, m.top, m.selected.clone(), m.path.clone()),
        before,
        "Esc closes Places without moving listing cursor, scroll, selection, or path"
    );

    // Reopen, navigate to Trash with j/Down, press Enter -> opens Trash browser.
    open_with_snapshot(&mut m, settings.clone(), sample_snapshot());
    let trash_idx = m
        .places
        .picker()
        .unwrap()
        .entries
        .iter()
        .position(|e| e.target == Target::Trash)
        .unwrap();
    let start = m.places.picker().unwrap().cursor;
    for _ in start..trash_idx {
        actions::key(&mut m, &Key::character('j', ""), &map, &mut wire).unwrap();
    }
    assert_eq!(m.places.picker().unwrap().cursor, trash_idx);
    actions::key(&mut m, &Key::named("Return", ""), &map, &mut wire).unwrap();
    assert!(!m.places.is_open());
    assert!(m.prompts.trash.is_some());
    let sent = drain(&mut wire);
    assert!(sent.iter().any(|v| text(v, "c") == "trashbrowse"));

    // Places can also open from inside Trash and jump straight to a favorite.
    open_with_snapshot(&mut m, settings, sample_snapshot());
    let work_idx = m
        .places
        .picker()
        .unwrap()
        .entries
        .iter()
        .position(|e| e.label == "Work")
        .unwrap();
    m.places.open.as_mut().unwrap().cursor = work_idx;
    actions::key(&mut m, &Key::named("Return", ""), &map, &mut wire).unwrap();
    let sent = drain(&mut wire);
    let list_req = sent.iter().find(|v| text(v, "c") == "list").unwrap();
    assert_eq!(text(list_req, "path"), "/srv/work");
    wire::finish(wire, reader);
}

#[test]
fn presets_bind_places_without_conflict_and_preserve_go_to_folder() {
    let map = Map::load();
    for preset in ["default", "vim", "mac", "windows", "commander", "yazi"] {
        assert_eq!(
            map.action(&Key::character('b', ""), preset),
            "sidebar",
            "{preset} b"
        );
        if preset == "yazi" {
            assert_eq!(map.action(&Key::character('B', "ctrl"), preset), "pageUp");
            assert_eq!(
                map.sequence("g", &Key::character('p', ""), preset, "listing"),
                "sidebar"
            );
            assert_eq!(
                map.sequence("g", &Key::named("Space", ""), preset, "listing"),
                "pathBar"
            );
        } else {
            assert_eq!(
                map.action(&Key::character('B', "ctrl"), preset),
                "sidebar",
                "{preset} ctrl-b"
            );
            assert_eq!(
                map.action(&Key::character(':', ""), preset),
                "pathBar",
                "{preset} :"
            );
            assert_eq!(
                map.action(&Key::character('L', "ctrl"), preset),
                "pathBar",
                "{preset} ctrl-l"
            );
        }
    }

    // Verify Go-to-folder and #385 jump request still work after Places is added.
    let (mut wire, reader) = wire::echo_wire();
    let mut m = listing(&mut wire, "default", &Json::Null);
    actions::key(&mut m, &Key::character('L', "ctrl"), &map, &mut wire).unwrap();
    assert_eq!(m.editor.as_ref().map(|e| e.kind), Some("path"));
    let sent = drain(&mut wire);
    assert!(sent.iter().any(|v| text(v, "c") == "jump"));
    wire::finish(wire, reader);
}

#[test]
fn tui_places_filters_user_hidden_devices_from_lsblk_and_mountinfo() {
    let lsblk = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"nvme0n1","path":"/dev/nvme0n1","type":"disk","children":["#,
        r#"{"name":"nvme0n1p5","path":"/dev/nvme0n1p5","type":"part","mountpoints":["/"],"fstype":"btrfs"}"#,
        r#"]},"#,
        r#"{"name":"sda1","path":"/dev/sda1","type":"part","label":"WorkSSD","mountpoints":["/run/media/gm/WorkSSD"],"fstype":"ext4","partuuid":"aaaa1111-2222-3333-4444-555566667777"},"#,
        r#"{"name":"sda2","path":"/dev/sda2","type":"part","label":"Media","mountpoints":["/run/media/gm/Media"],"fstype":"exfat","partuuid":"bbbb1111-2222-3333-4444-555566667777"}"#,
        r#"]}"#,
    );
    let snap = Snapshot {
        lsblk: lsblk.into(),
        ..sample_snapshot()
    };
    let hidden = flea::jsondoc::parse(
        r#"{"places":{"hiddenDevices":[{"id":"partuuid:aaaa1111-2222-3333-4444-555566667777","label":"WorkSSD"}]}}"#,
    )
    .unwrap();
    let entries = sources::collect(&hidden, &snap);
    let devs: Vec<&str> = entries
        .iter()
        .filter(|e| e.section == Section::Devices)
        .map(|e| e.label.as_str())
        .collect();
    assert!(
        !devs.contains(&"WorkSSD"),
        "hidden volume stays out of TUI Places: {devs:?}"
    );
    assert!(
        devs.contains(&"Media"),
        "visible sibling stays in TUI Places: {devs:?}"
    );
}

#[path = "places_more_tests.rs"]
mod more_tests;
