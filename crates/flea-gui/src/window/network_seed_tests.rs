//! M3: NETWORK's saved places and kernel mounts are in frame one, and gio's answer refines those rows where they stand.
use super::super::seed::{Probe, Seed};
use super::*;

const MARKS: &str = "smb://nas/media Media\nsftp://box/ Box\nfile:///home/u/Docs Docs\n";
const MOUNTS: &str = "31 31 0:31 / /mnt/export rw - nfs4 nas:/export rw\n";
const GIO: &str =
    "Mount(0): Stray -> smb://other/share/\nMount(1): Box -> sftp://box/\nMount(2): Media -> smb://nas/media/\n";

/// The NETWORK rows as painted: label, top edge and whether the row is mounted.
fn painted(shell: &Entity<Shell>, cx: &gpui::App) -> Vec<(String, f32, bool)> {
    let producer = shell.read(cx).rail.as_ref().unwrap().places.read(cx);
    let laid = producer.laid.borrow();
    producer
        .entries()
        .iter()
        .enumerate()
        .filter(|(_, row)| row.group == Group::Network)
        .map(|(at, row)| {
            let top = laid.row(at).expect("a painted row").rect.y;
            (row.label.clone(), top, row.mounted == Some(true))
        })
        .collect()
}

#[gpui::test]
fn network_draws_in_frame_one_and_gio_refines_it_without_moving_a_row(cx: &mut TestAppContext) {
    let recorder = Rc::new(Recorder::default());
    let (shell, mut cx, _lines) = open(recorder.clone(), cx);
    let sandbox = sandbox_bookmarks(&shell, &mut cx);
    let (marks, mounts) = (sandbox.join("bookmarks"), sandbox.join("mountinfo"));
    std::fs::write(&marks, MARKS).unwrap();
    std::fs::write(&mounts, MOUNTS).unwrap();
    let seeded = cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let mut sources = shell.network().unwrap().sources.clone();
            sources.mountinfo = mounts.clone();
            let (send, probe) = Probe::fixture();
            send.try_send(Seed::read(&sources, &marks)).ok().unwrap();
            let join = shell.rail.as_mut().unwrap();
            // The first render builds the network join, so this frame is that render again.
            (join.network, join.network_seed) = (None, Some(probe));
            cx.notify();
        });
        window.refresh();
        window.draw(cx);
        shell.update(cx, |shell, _| {
            let network = shell.network().unwrap();
            assert!(!network.built, "gio has not answered");
            network.bookmarks = marks.clone();
            network.sources.mountinfo = mounts.clone();
        });
        painted(&shell, cx)
    });
    let names = |rows: &[(String, f32, bool)]| {
        rows.iter()
            .map(|(label, _, mounted)| (label.clone(), *mounted))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names(&seeded),
        [
            ("Media".into(), false),
            ("Box".into(), false),
            ("export".into(), true)
        ],
        "frame one, before gio"
    );

    recorder.answer(recorder.find("-li")[0], 0, GIO);
    cx.run_until_parked();
    frame(&mut cx);
    let refined = cx.update(|_, cx| painted(&shell, cx));
    assert_eq!(
        names(&refined),
        [
            ("Media".into(), true),
            ("Box".into(), true),
            ("export".into(), true),
            ("Stray".into(), true)
        ],
        "gio marks what is mounted and adds what only it knows after them"
    );
    for (before, after) in seeded.iter().zip(&refined) {
        assert_eq!((&before.0, before.1), (&after.0, after.1), "a row moved");
    }
    assert!(sandbox.is_absolute() && sandbox.join(".flea-test-sandbox").exists());
    std::fs::remove_dir_all(&sandbox).unwrap();
}

#[gpui::test]
fn a_seed_that_lands_after_gios_rebuild_changes_nothing(cx: &mut TestAppContext) {
    let recorder = Rc::new(Recorder::default());
    let (shell, mut cx, _lines) = open(recorder.clone(), cx);
    let (send, probe) = Probe::fixture();
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let join = shell.rail.as_mut().unwrap();
            (join.network, join.network_seed) = (None, Some(probe));
            shell.ensure_network(window, cx);
        })
    });
    recorder.answer(recorder.find("-li")[0], 0, "Mount(0): Box -> sftp://box/\n");
    cx.run_until_parked();
    let sandbox = sandbox_bookmarks(&shell, &mut cx);
    let marks = sandbox.join("bookmarks");
    std::fs::write(&marks, MARKS).unwrap();
    let sources = shell.update(&mut cx, |shell, _| shell.network().unwrap().sources.clone());
    let _ = send.try_send(Seed::read(&sources, &marks));
    cx.run_until_parked();
    frame(&mut cx);
    let rows = cx.update(|_, cx| painted(&shell, cx));
    assert_eq!(rows.len(), 1, "{rows:?}");
    let bad = sandbox.join("bad-bookmarks");
    std::fs::write(&bad, b"smb://nas/media Media\n\xff\n").unwrap();
    let mut bad_sources = sources.clone();
    bad_sources.mountinfo = sandbox.join("no-mountinfo");
    let bad_seed = Seed::read(&bad_sources, &bad);
    assert!(bad_seed.rows.is_empty() && bad_seed.labels.is_empty());
    let huge = sandbox.join("huge-bookmarks");
    std::fs::write(&huge, "smb://nas/media Media\n".repeat(4000)).unwrap();
    let huge_seed = Seed::read(&bad_sources, &huge);
    assert!(huge_seed.rows.is_empty() && huge_seed.labels.is_empty());
    let dir_seed = Seed::read(&bad_sources, &sandbox);
    assert!(dir_seed.rows.is_empty() && dir_seed.labels.is_empty());
    assert!(sandbox.is_absolute() && sandbox.join(".flea-test-sandbox").exists());
    std::fs::remove_dir_all(&sandbox).unwrap();
}
