//! An idle fstab automount keeps its NETWORK row, and opening the row opens its folder, which is what mounts it.
use super::super::cloud::{read_fstab, Sources};
use super::*;
use std::os::unix::fs::symlink;

const FSTAB: &str =
    "//nas/media /fixture/nas cifs noauto,x-systemd.automount,x-gvfs-name=My%20NAS 0 0\n";
const IDLE: &str =
    "1 0 8:1 / / rw - ext4 /dev/root rw\n40 1 0:33 / /fixture/nas rw - autofs systemd-1 rw\n";
const SHARE: &str = "41 40 0:44 / /fixture/nas rw - cifs //nas/media rw\n";

fn rows(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<rail::RailEntry> {
    cx.update(|_, cx| {
        let producer = shell.read(cx).rail.as_ref().unwrap().places.read(cx);
        let mut rows = producer.entries().to_vec();
        rows.retain(|row| row.group == Group::Network);
        rows
    })
}

#[gpui::test]
fn an_idle_automount_row_opens_its_folder_and_offers_no_unmount(cx: &mut TestAppContext) {
    let recorder = Rc::new(Recorder::default());
    let (shell, mut cx, mut lines) = open(recorder.clone(), cx);
    let sandbox = sandbox_bookmarks(&shell, &mut cx);
    let (fstab, mounts) = (sandbox.join("fstab"), sandbox.join("mountinfo"));
    std::fs::write(&fstab, FSTAB).unwrap();
    std::fs::write(&mounts, IDLE).unwrap();
    let rebuild = |cx: &mut VisualTestContext| {
        shell.update(cx, |shell, cx| {
            let sources = &mut shell.network().unwrap().sources;
            (sources.fstab, sources.mountinfo) = (fstab.clone(), mounts.clone());
            shell.network_rows(cx);
        });
        cx.run_until_parked();
        frame(cx);
        rows(&shell, cx)
    };
    let idle = rebuild(&mut cx);
    assert_eq!(idle.len(), 1, "{idle:?}");
    assert_eq!((&*idle[0].label, idle[0].mounted), ("My NAS", Some(false)));
    assert!(!idle[0].releasable);

    let row = shell
        .update(&mut cx, |shell, _| shell.network_row(&idle[0]))
        .unwrap();
    let actions: Vec<_> = menus::rows(&row).iter().map(|e| e.action.clone()).collect();
    assert_eq!(actions, ["open"]);
    assert!(menus::unmount(&row, "").is_none());

    drain(&mut lines[0]);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.network_activate(0, &idle[0], window, cx)
        })
    });
    frame(&mut cx);
    assert!(
        drain(&mut lines[0])
            .iter()
            .any(|line| line.contains("/fixture/nas")),
        "the pane lists the folder, which triggers systemd's automount"
    );
    assert!(recorder.mounts().is_empty(), "gio mounts nothing");

    std::fs::write(&mounts, format!("{IDLE}{SHARE}")).unwrap();
    let live = rebuild(&mut cx);
    assert_eq!(live.len(), 1, "{live:?}");
    assert_eq!((&*live[0].label, live[0].mounted), ("My NAS", Some(true)));

    assert!(sandbox.is_absolute() && sandbox.join(".flea-test-sandbox").exists());
    std::fs::remove_dir_all(&sandbox).unwrap();
}

fn scratch() -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "flea-fstab-{}-{:?}",
        std::process::id(),
        std::time::SystemTime::now()
    ));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join(".flea-test-sandbox"), "").unwrap();
    root
}

// NixOS: /etc/fstab links to /etc/static/fstab, which links into /nix/store.
#[test]
fn a_linked_fstab_lists_its_automounts() {
    let root = scratch();
    std::fs::create_dir_all(root.join("static")).unwrap();
    std::fs::write(root.join("store-fstab"), FSTAB).unwrap();
    symlink(root.join("store-fstab"), root.join("static/fstab")).unwrap();
    symlink("static/fstab", root.join("fstab")).unwrap();
    std::fs::write(root.join("mountinfo"), IDLE).unwrap();
    assert_eq!(read_fstab(&root.join("fstab")), FSTAB);

    let mut sources = Sources::default();
    sources.fstab = root.join("fstab");
    sources.mountinfo = root.join("mountinfo");
    let rows = sources.load_rows("", "", &sources.read_mountinfo());
    assert_eq!(rows.len(), 1, "{rows:?}");
    let row = &rows[0];
    assert_eq!(
        (&*row.path, &*row.label, row.mounted),
        ("/fixture/nas", "My NAS", false)
    );
    assert!(root.is_absolute() && root.join(".flea-test-sandbox").exists());
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_special_oversized_or_missing_fstab_reads_as_no_entries_without_blocking() {
    let root = scratch();
    let made = std::process::Command::new("mkfifo")
        .arg(root.join("pipe"))
        .status();
    assert!(made.unwrap().success());
    std::fs::create_dir(root.join("folder")).unwrap();
    symlink(root.join("pipe"), root.join("pipe-link")).unwrap();
    symlink(root.join("gone"), root.join("dangling")).unwrap();
    std::fs::write(root.join("full"), "#".repeat(65_536)).unwrap();
    std::fs::write(root.join("huge"), "#".repeat(65_537)).unwrap();
    assert_eq!(read_fstab(&root.join("full")).len(), 65_536);
    for name in ["pipe", "pipe-link", "folder", "dangling", "huge", "missing"] {
        let (send, answer) = std::sync::mpsc::channel();
        let path = root.join(name);
        // A blocked open never returns, so the read runs on a thread and only its answer is waited for.
        std::thread::spawn(move || send.send(read_fstab(&path)));
        let text = answer.recv_timeout(std::time::Duration::from_secs(5));
        assert_eq!(text.as_deref(), Ok(""), "{name}");
    }
    assert!(root.is_absolute() && root.join(".flea-test-sandbox").exists());
    std::fs::remove_dir_all(&root).unwrap();
}
