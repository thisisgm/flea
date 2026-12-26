use super::*;
use crate::jsondoc::{self, Json};
use crate::tui::{
    actions,
    input::Key,
    keymap::Map,
    model::Model,
    render,
    wire::{self, text},
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

fn listing_at(wire: &mut wire::Wire, path: PathBuf, settings: &Json) -> Model {
    let mut m = Model::new(path, settings);
    m.columns = 90;
    m.resize_body(render::body_height(24));
    m.open(m.path.clone(), wire).unwrap();
    m.receive(jsondoc::parse(r#"{"t":"listed","n":1}"#).unwrap(), wire)
        .unwrap();
    m.receive(
        jsondoc::parse(r#"{"t":"rows","start":0,"rows":[{"n":"a","d":true}]}"#).unwrap(),
        wire,
    )
    .unwrap();
    drain(wire);
    m
}

fn drain(wire: &mut wire::Wire) -> Vec<Json> {
    wire.send(vec![("c", wire::word("fence"))]).unwrap();
    let mut out = Vec::new();
    loop {
        let value = wire
            .events
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .unwrap();
        if text(&value, "c") == "fence" {
            return out;
        }
        out.push(value);
    }
}

fn attach_probe(m: &mut Model) -> mpsc::Sender<probe::ProbeUpdate> {
    let (tx, rx) = mpsc::channel();
    m.places.open.as_mut().unwrap().probe = Some(probe::Probe::from_receiver(rx));
    tx
}

fn send_and_poll(m: &mut Model, tx: &mpsc::Sender<probe::ProbeUpdate>, snap: Snapshot) {
    tx.send(probe::ProbeUpdate {
        settings_json: None,
        snap,
    })
    .unwrap();
    poll(m);
}

fn selected(m: &Model) -> &Entry {
    let p = m.places.picker().unwrap();
    &p.entries[p.cursor]
}

fn test_home() -> PathBuf {
    Snapshot::immediate()
        .home
        .expect("HOME must be an absolute path in test environment")
}

#[test]
fn poll_preserves_selected_network_favorite_and_share_when_gio_resolves() {
    let home = test_home();
    let local = PathBuf::from("/run/user/1000/gvfs/smb-share:server=nas,share=isos");
    let settings = jsondoc::parse(
        r#"{"places":{"favourites":[{"label":"Work","path":"/srv/work"},{"label":"ISOs Fav","path":"smb://nas/isos/"}]}}"#,
    )
    .unwrap();
    let map = Map::load();
    let (mut wire, reader) = wire::echo_wire();
    let mut m = listing_at(&mut wire, home.clone(), &settings);

    open(&mut m);
    let tx = attach_probe(&mut m);
    let stage1 = Snapshot {
        home: Some(home),
        downloads: sources::DownloadsProbe::Present,
        ..Snapshot::default()
    };
    send_and_poll(&mut m, &tx, stage1.clone());

    let fav_idx = m
        .places
        .picker()
        .unwrap()
        .entries
        .iter()
        .position(|e| e.section == Section::Favorites && e.label == "ISOs Fav")
        .unwrap();
    while m.places.picker().unwrap().cursor < fav_idx {
        actions::key(&mut m, &Key::character('j', ""), &map, &mut wire).unwrap();
    }
    assert_eq!(selected(&m).label, "ISOs Fav");
    assert_eq!(
        selected(&m).target,
        Target::Network("smb://nas/isos/".into())
    );

    let mut gio_paths = HashMap::new();
    gio_paths.insert("smb://nas/isos".into(), local.clone());
    let gio = "Mount(0): isos on nas -> smb://nas/isos/\n".to_owned();
    send_and_poll(
        &mut m,
        &tx,
        Snapshot {
            gio: gio.clone(),
            gio_paths: gio_paths.clone(),
            ..stage1.clone()
        },
    );
    assert_eq!(selected(&m).section, Section::Favorites);
    assert_eq!(selected(&m).label, "ISOs Fav");
    assert_eq!(selected(&m).target, Target::Path(local.clone()));

    actions::key(&mut m, &Key::named("Return", ""), &map, &mut wire).unwrap();
    assert!(!m.places.is_open());
    assert!(m.error.is_empty(), "unexpected error: {}", m.error);
    let sent = drain(&mut wire);
    let list_req = sent.iter().find(|v| text(v, "c") == "list").unwrap();
    assert_eq!(text(list_req, "path"), local.to_string_lossy());

    // Section::Network row also keeps selection when gio_paths resolves Target::Network -> Path.
    open(&mut m);
    let tx = attach_probe(&mut m);
    send_and_poll(
        &mut m,
        &tx,
        Snapshot {
            gio: gio.clone(),
            ..stage1.clone()
        },
    );
    let net_idx = m
        .places
        .picker()
        .unwrap()
        .entries
        .iter()
        .position(|e| e.section == Section::Network)
        .unwrap();
    while m.places.picker().unwrap().cursor < net_idx {
        actions::key(&mut m, &Key::character('j', ""), &map, &mut wire).unwrap();
    }
    assert_eq!(
        selected(&m).target,
        Target::Network("smb://nas/isos/".into())
    );
    send_and_poll(
        &mut m,
        &tx,
        Snapshot {
            gio,
            gio_paths,
            ..stage1
        },
    );
    assert_eq!(selected(&m).section, Section::Network);
    assert_eq!(selected(&m).target, Target::Path(local));
    wire::finish(wire, reader);
}

#[test]
fn open_and_poll_auto_preselects_downloads_and_device_mounts() {
    let home = test_home();
    let (mut wire, reader) = wire::echo_wire();
    let stage1 = Snapshot {
        home: Some(home.clone()),
        user_dirs: "XDG_DOWNLOAD_DIR=\"$HOME/Downloads\"\nXDG_DOCUMENTS_DIR=\"$HOME/Documents\"\n"
            .into(),
        downloads: sources::DownloadsProbe::Present,
        mountinfo:
            "22 1 254:0 / / rw - ext4 /dev/vda1 rw\n41 22 254:16 / /data rw - ext4 /dev/vdb1 rw\n"
                .into(),
        ..Snapshot::default()
    };
    let lsblk = r#"{"blockdevices":[{"name":"vdb1","path":"/dev/vdb1","label":"WorkDrive","mountpoints":["/data"],"fsroots":["/"],"rm":false,"ro":false,"tran":"virtio","size":128000000000,"type":"part","fstype":"ext4"}]}"#;

    // Opened inside ~/Downloads: Stage 0 starts at Home, Stage 1 and 2 auto-preselect Downloads.
    let mut m = listing_at(&mut wire, home.join("Downloads/sub"), &Json::Null);
    open(&mut m);
    assert_eq!(selected(&m).label_key, "places.row.home");
    let tx = attach_probe(&mut m);
    send_and_poll(&mut m, &tx, stage1.clone());
    assert_eq!(selected(&m).label_key, "places.row.downloads");
    // Unbound key press does not freeze auto selection before Stage 2.
    actions::key(&mut m, &Key::character('x', ""), &Map::load(), &mut wire).unwrap();
    send_and_poll(
        &mut m,
        &tx,
        Snapshot {
            lsblk: lsblk.into(),
            ..stage1.clone()
        },
    );
    assert_eq!(selected(&m).label_key, "places.row.downloads");

    // Opened inside /data/projects: Stage 1 and Stage 2 auto-preselect the /data device row.
    let mut m_dev = listing_at(&mut wire, PathBuf::from("/data/projects"), &Json::Null);
    open(&mut m_dev);
    let tx = attach_probe(&mut m_dev);
    send_and_poll(&mut m_dev, &tx, stage1.clone());
    assert_eq!(selected(&m_dev).section, Section::Devices);
    assert_eq!(
        selected(&m_dev).target,
        Target::Path(PathBuf::from("/data"))
    );

    send_and_poll(
        &mut m_dev,
        &tx,
        Snapshot {
            lsblk: lsblk.into(),
            ..stage1
        },
    );
    assert_eq!(selected(&m_dev).section, Section::Devices);
    assert_eq!(selected(&m_dev).label, "WorkDrive");
    assert_eq!(
        selected(&m_dev).target,
        Target::Path(PathBuf::from("/data"))
    );
    wire::finish(wire, reader);
}

#[test]
fn open_and_poll_preserves_user_movement_before_probe_updates() {
    let home = test_home();
    let map = Map::load();
    let (mut wire, reader) = wire::echo_wire();
    let mut m = listing_at(&mut wire, home.join("Downloads"), &Json::Null);

    open(&mut m);
    actions::key(&mut m, &Key::character('j', ""), &map, &mut wire).unwrap();
    assert_eq!(selected(&m).target, Target::Trash);

    let tx = attach_probe(&mut m);
    send_and_poll(
        &mut m,
        &tx,
        Snapshot {
            home: Some(home),
            user_dirs:
                "XDG_DOWNLOAD_DIR=\"$HOME/Downloads\"\nXDG_DOCUMENTS_DIR=\"$HOME/Documents\"\n"
                    .into(),
            downloads: sources::DownloadsProbe::Present,
            mountinfo: "41 22 254:16 / /data rw - ext4 /dev/vdb1 rw\n".into(),
            ..Snapshot::default()
        },
    );
    assert_eq!(
        selected(&m).target,
        Target::Trash,
        "explicit user movement before Stage 1 must not jump back to Downloads"
    );
    wire::finish(wire, reader);
}

#[test]
fn poll_preserves_selected_kernel_cifs_and_nfs_shares_when_gio_adds_file_uri() {
    let home = test_home();
    let map = Map::load();
    let (mut wire, reader) = wire::echo_wire();
    for (mountinfo, gio, expected) in [
        (
            "55 22 0:42 / /run/media/gm/nas rw - cifs //nas.local/media rw\n",
            "Mount(0): nas -> file:///run/media/gm/nas\n",
            "/run/media/gm/nas",
        ),
        (
            "56 22 0:43 / /mnt/tank rw - nfs4 nas.local:/tank rw\n",
            "Mount(0): tank -> file:///mnt/tank\n",
            "/mnt/tank",
        ),
    ] {
        let mut m = listing_at(&mut wire, home.clone(), &Json::Null);
        open(&mut m);
        let tx = attach_probe(&mut m);
        let stage1 = Snapshot {
            home: Some(home.clone()),
            downloads: sources::DownloadsProbe::Present,
            mountinfo: mountinfo.into(),
            ..Snapshot::default()
        };
        send_and_poll(&mut m, &tx, stage1.clone());
        let idx = m
            .places
            .picker()
            .unwrap()
            .entries
            .iter()
            .position(|e| {
                e.section == Section::Network && e.target == Target::Path(expected.into())
            })
            .unwrap();
        while m.places.picker().unwrap().cursor < idx {
            actions::key(&mut m, &Key::character('j', ""), &map, &mut wire).unwrap();
        }
        send_and_poll(
            &mut m,
            &tx,
            Snapshot {
                gio: gio.into(),
                ..stage1
            },
        );
        assert_eq!(selected(&m).section, Section::Network);
        assert_eq!(selected(&m).target, Target::Path(expected.into()));
        actions::key(&mut m, &Key::named("Return", ""), &map, &mut wire).unwrap();
        assert!(!m.places.is_open());
        let sent = drain(&mut wire);
        let list_req = sent.iter().find(|v| text(v, "c") == "list").unwrap();
        assert_eq!(text(list_req, "path"), expected);
    }
    wire::finish(wire, reader);
}
