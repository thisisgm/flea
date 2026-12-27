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
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

fn basic_model(wire: &mut wire::Wire) -> Model {
    let mut m = Model::new(PathBuf::from("/listing"), &Json::Null);
    m.open(m.path.clone(), wire).unwrap();
    m.receive(jsondoc::parse(r#"{"t":"listed","n":1}"#).unwrap(), wire)
        .unwrap();
    m.receive(
        jsondoc::parse(r#"{"t":"rows","start":0,"rows":[{"n":"a","d":true}]}"#).unwrap(),
        wire,
    )
    .unwrap();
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

#[test]
fn fifo_read_bounded_returns_immediately_and_probe_disconnect_clears_running() {
    let dir = crate::backend::testdir::TestDir::new("places-fifo");
    let fifo = dir.join("bookmarks");
    assert!(std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap()
        .success());
    let (tx, rx) = std::sync::mpsc::channel();
    let path = fifo.clone();
    std::thread::spawn(move || {
        let _ = tx.send(probe::read_bounded(&path));
    });
    assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), "");
    assert!(!probe::read_table(Path::new("/proc/self/mountinfo")).is_empty());
    let fstab = dir.join("fstab");
    std::fs::write(&fstab, b"nas:/data /mnt/caf\xe9 nfs x-gvfs-hide 0 0\n").unwrap();
    assert_eq!(probe::read_table(&fstab), "nas:/data /mnt/caf\\351 nfs x-gvfs-hide 0 0\n");

    let (mut wire, reader) = wire::echo_wire();
    let mut m = basic_model(&mut wire);
    open_with_snapshot(
        &mut m,
        Json::Null,
        Snapshot {
            home: Some(PathBuf::from("/home/alice")),
            ..Snapshot::default()
        },
    );
    let (ptx, prx) = std::sync::mpsc::channel();
    drop(ptx);
    m.places.open.as_mut().unwrap().probe = Some(probe::Probe::from_receiver(prx));
    assert!(m.places.running());
    poll(&mut m);
    assert!(!m.places.running());
    wire::finish(wire, reader);
}

#[test]
fn favourites_validate_missing_label_and_file_uri_authority_and_nul() {
    let settings = jsondoc::parse(
        r#"{"places":{"favourites":[{"path":"/tmp"},{"label":123,"path":"/tmp"},{"label":"NulUri","path":"file:///tmp/bad%00tail"},{"label":"Local","path":"file://localhost/tmp"},{"label":"Other","path":"file://otherbox/tmp"}]}}"#,
    )
    .unwrap();
    let entries = sources::collect(
        &to_lib_json(&settings),
        &Snapshot {
            home: Some(PathBuf::from("/home/alice")),
            ..Snapshot::default()
        },
    );
    let favs: Vec<_> = entries
        .iter()
        .filter(|e| e.section == Section::Favorites)
        .collect();
    assert!(matches!(
        favs[0].target,
        Target::Invalid {
            reason: RecordError::LabelBlank,
            ..
        }
    ));
    assert!(matches!(
        favs[1].target,
        Target::Invalid {
            reason: RecordError::LabelBlank,
            ..
        }
    ));
    assert!(matches!(
        favs[2].target,
        Target::Invalid {
            reason: RecordError::InvalidPath,
            ..
        }
    ));
    assert_eq!(favs[3].target, Target::Path(PathBuf::from("/tmp")));
    assert!(matches!(
        favs[4].target,
        Target::Invalid {
            reason: RecordError::InvalidPath,
            ..
        }
    ));
    assert_eq!(paths::decode_file_uri("Downloads"), None);
    assert_eq!(
        paths::decode_file_uri("LOCALHOST/var"),
        Some(PathBuf::from("/var"))
    );
}

#[test]
fn open_is_nonblocking_and_poll_populates_background_probe_results() {
    let dir = crate::backend::testdir::TestDir::new("places-open-nonblock");
    let store = crate::uistore::Store::at(&dir.join("state"), &dir.join("config"));
    let (mut wire, reader) = wire::echo_wire();
    let mut m = basic_model(&mut wire);
    m.store = Some(store);

    // open() uses cached settings and Snapshot::immediate() without blocking on disk.
    open(&mut m);
    assert!(m.places.is_open());
    let instant_entries = &m.places.picker().unwrap().entries;
    assert!(instant_entries.iter().any(|e| e.target == Target::Trash));
    assert!(
        !instant_entries
            .iter()
            .any(|e| e.label_key == "places.row.downloads"),
        "instant snapshot must not stat HOME/Downloads on the UI thread"
    );

    // Feed a background probe update with fresh ui.json favorites, Downloads, Devices, and Network.
    let (ptx, prx) = std::sync::mpsc::channel();
    m.places.open.as_mut().unwrap().probe = Some(probe::Probe::from_receiver(prx));
    assert!(m.places.running());
    ptx.send(probe::ProbeUpdate {
        settings_json: Some(
            r#"{"places":{"favourites":[{"label":"FreshFav","path":"/srv/fresh"}]}}"#.into(),
        ),
        snap: Snapshot {
            home: Some(PathBuf::from("/home/alice")),
            downloads: sources::DownloadsProbe::Present,
            mountinfo: "40 1 8:1 / /data rw - ext4 /dev/vdb1 rw\n".into(),
            ..Snapshot::default()
        },
    })
    .unwrap();
    drop(ptx);
    poll(&mut m);
    assert!(!m.places.running());
    let entries = &m.places.picker().unwrap().entries;
    assert!(entries
        .iter()
        .any(|e| e.label_key == "places.row.downloads"));
    assert!(entries
        .iter()
        .any(|e| e.label == "FreshFav" && e.target == Target::Path(PathBuf::from("/srv/fresh"))));
    assert!(
        entries
            .iter()
            .any(|e| e.section == Section::Devices
                && e.target == Target::Path(PathBuf::from("/data")))
    );
    wire::finish(wire, reader);
}

#[test]
fn mounted_gio_share_and_favorite_open_local_gvfs_path() {
    let info = "uri: smb://nas/isos/\nlocal path: /run/user/1000/gvfs/smb-share:server=nas,share=isos\nunix mount: gvfsd-fuse\n";
    let local = paths::parse_gio_local_path("smb://nas/isos/", info).unwrap();
    assert_eq!(
        local,
        PathBuf::from("/run/user/1000/gvfs/smb-share:server=nas,share=isos")
    );
    assert_eq!(
        paths::parse_gio_local_path("smb://nas/isos/", "ruta local: /x"),
        None
    );

    let mut gio_paths = HashMap::new();
    gio_paths.insert("smb://nas/isos".into(), local.clone());
    assert_eq!(
        paths::resolve_gio_local("smb://nas/isos/linux%2024", &gio_paths),
        Some(local.join("linux 24"))
    );
    assert_eq!(
        paths::resolve_gio_local("smb://nas/isos/../../etc", &gio_paths),
        None
    );

    let settings = jsondoc::parse(
        r#"{"places":{"favourites":[{"label":"ISOs Fav","path":"smb://nas/isos/"},{"label":"Linux Fav","path":"smb://nas/isos/linux"}]}}"#,
    )
    .unwrap();
    let snap = Snapshot {
        home: Some(PathBuf::from("/home/alice")),
        gio: "Mount(0): isos on nas -> smb://nas/isos/\n".into(),
        gio_paths,
        ..Snapshot::default()
    };

    let (mut wire, reader) = wire::echo_wire();
    let mut m = basic_model(&mut wire);
    drain(&mut wire);
    open_with_snapshot(&mut m, settings, snap);

    let picker = m.places.picker().unwrap();
    let net_idx = picker
        .entries
        .iter()
        .position(|e| e.section == Section::Network && e.target == Target::Path(local.clone()))
        .expect("mounted GIO share must resolve to local GVFS path");
    assert!(picker.entries.iter().any(|e| {
        e.section == Section::Favorites
            && e.label == "ISOs Fav"
            && e.target == Target::Path(local.clone())
    }));
    assert!(picker.entries.iter().any(|e| {
        e.section == Section::Favorites
            && e.label == "Linux Fav"
            && e.target == Target::Path(local.join("linux"))
    }));

    // Pressing Enter on the mounted GIO share navigates to its local GVFS directory.
    m.places.open.as_mut().unwrap().cursor = net_idx;
    actions::key(&mut m, &Key::named("Return", ""), &Map::load(), &mut wire).unwrap();
    assert!(
        m.error.is_empty(),
        "must not fail with network_unavailable: {}",
        m.error
    );
    let sent = drain(&mut wire);
    let list_req = sent.iter().find(|v| text(v, "c") == "list").unwrap();
    assert_eq!(
        text(list_req, "path"),
        "/run/user/1000/gvfs/smb-share:server=nas,share=isos"
    );
    wire::finish(wire, reader);
}

#[test]
fn shrinking_terminal_keeps_selected_entry_visible() {
    let mut favs = Vec::new();
    for i in 0..14 {
        favs.push(format!(r#"{{"label":"Fav{i:02}","path":"/srv/f{i:02}"}}"#));
    }
    let settings = jsondoc::parse(&format!(
        r#"{{"places":{{"favourites":[{}],"showDevices":false,"showNetwork":false}}}}"#,
        favs.join(",")
    ))
    .unwrap();
    let snap = Snapshot {
        home: Some(PathBuf::from("/home/alice")),
        ..Snapshot::default()
    };
    let (mut wire, reader) = wire::echo_wire();
    let mut m = basic_model(&mut wire);
    m.columns = 80;
    m.resize_body(render::body_height(30));
    open_with_snapshot(&mut m, settings, snap);

    let last = m.places.picker().unwrap().entries.len() - 1;
    m.places.open.as_mut().unwrap().cursor = last;
    let wide = draw::card(&m, m.places.picker().unwrap());
    ensure_visible(m.places.open.as_mut().unwrap(), wide.shown);

    // Shrink terminal height dramatically; selected entry must remain in the visible window.
    m.resize_body(render::body_height(10));
    let picker = m.places.picker().unwrap();
    let small = draw::card(&m, picker);
    let row_at = picker
        .rows
        .iter()
        .position(|r| *r == Row::Entry(last))
        .unwrap();
    assert!(small.shown > 0);
    assert!(
        row_at >= small.top && row_at < small.top + small.shown,
        "selected row {row_at} hidden after resize: top={} shown={}",
        small.top,
        small.shown
    );
    assert_eq!(picker.top, small.top);
    wire::finish(wire, reader);
}

#[test]
fn capture_stdout_times_out_promptly_without_hanging() {
    let cancel = AtomicBool::new(false);
    let started = Instant::now();
    let out = probe::capture_stdout_within(
        &["sh", "-c", "sleep 10"],
        &cancel,
        Duration::from_millis(40),
        false,
    );
    assert_eq!(out, None);
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "timed-out child must not stall the probe thread"
    );
}
