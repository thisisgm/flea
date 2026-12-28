use super::round2_tests::{blocked, copying, omarchy, EXT4};
use super::tests::{copy_work, make_ops, push_job};
use super::*;
use crate::backend::jobwork::Spec;
use crate::backend::undo::{Entry, ItemIdentity, Journal};
use crate::backend::{gvfsroot, iomount, jobs::State, ops, opsdispatch, renamecompat, testdir::TestDir};
use flea::bytename::ExactText;
use std::cell::Cell;
use std::os::fd::AsRawFd;
use std::os::unix::fs::symlink;
use std::time::{Duration, Instant};

const FILESYSTEMS: [(&str, &str); 3] = [
    ("0:50", "nfs4 nas:/export"),
    ("0:51", "fuse.sshfs nas:/export"),
    ("8:17", "fuseblk /dev/sdb1"),
];
const EIO: i32 = 5;

thread_local! {
    static LEAF_CHECKS: Cell<usize> = const { Cell::new(0) };
}

pub(super) fn leaf_check() {
    LEAF_CHECKS.with(|n| n.set(n.get() + 1));
}

// The mount the test folder really is on, so a worker's own check of it can pass.
pub(super) fn real_mount_id(dir: &Path) -> u32 {
    let held = std::fs::File::open(dir).unwrap();
    let info = std::fs::read_to_string(format!("/proc/self/fdinfo/{}", held.as_raw_fd())).unwrap();
    info.lines().find_map(|line| line.strip_prefix("mnt_id:")).unwrap().trim().parse().unwrap()
}

pub(super) fn server_body(mount: &Path, id: u32, kind: &str) -> String {
    let root = if id == 1 { 2 } else { 1 };
    format!(
        "{root} 0 8:1 / / rw - ext4 /dev/vda rw\n{id} {root} 0:50 / {} rw - {kind} rw\n",
        mount.display(),
    )
}

fn check_link_behind_the_job(source: bool) {
    let d = TestDir::new("opscope-r5-job-link");
    d.dir("run/omarchy-boot/top");
    let a = d.dir("home/user/a");
    let sub = d.dir("home/user/a/project/sub");
    let beside = d.dir("home/user/b");
    let disk = d.dir("disk");
    d.dir("disk/direct/project");
    symlink(&a, disk.join("link")).unwrap();
    let job = |folder: &str| {
        let project = disk.join(folder).join("project");
        if source { copying(project, d.dir("dst")) } else { copying(d.file("from/item", "data"), project) }
    };
    d.dir("from");
    for (dev, fs) in FILESYSTEMS {
        let body = format!("{}4 1 {dev} / {} rw - {fs} rw\n", omarchy(d.path()), disk.display());
        walk::set_forbid_probe(Some(disk.clone()));
        assert!(!blocked(&job("direct"), &sub, &body), "{fs}: direct path on an independent disk");
        assert!(!blocked(&job("direct"), &beside, &body), "{fs}: unrelated local folder");
        assert!(blocked(&job("link"), &sub, &body), "{fs}: the job goes through the link to this folder");
        walk::set_forbid_probe(None);
    }
}

#[test]
fn r5_link_in_a_remote_source_path_refuses_the_local_write() { check_link_behind_the_job(true); }

#[test]
fn r5_link_in_a_remote_destination_path_refuses_the_local_write() { check_link_behind_the_job(false); }

// Queues a real copy, whose own thread looks at the server, and leaves it waiting.
pub(super) fn queued(source: PathBuf, dest: PathBuf) -> Ops {
    let mut ops = make_ops();
    let spec = Spec { kind: "copy", label: "", target: Some(dest.clone()) };
    let (flags, tx) = (ops.detached.clone(), ops.tx.clone());
    ops.jobs.submit(&mut Vec::new(), 1, spec, copy_work(vec![source], dest, false), &flags, &tx);
    ops
}

pub(super) fn lands(ops: &mut Ops, dir: &Path, wait: Duration) -> bool {
    let (made, until) = (dir.join("fresh"), Instant::now() + wait);
    loop {
        opsdispatch::do_newfile(&mut Vec::new(), ops, &dir.exact_text(), "fresh", 11);
        if made.exists() || Instant::now() >= until {
            return made.exists();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn check_dispatcher(source: bool) {
    let d = TestDir::new("opscope-r5-dispatch");
    let sub = d.dir("local/a/project/sub");
    let beside = d.dir("local/b");
    let (disk, dst) = (d.dir("disk"), d.dir("dst"));
    let item = d.dir("from/item");
    d.dir("disk/direct/project");
    symlink(d.join("local/a"), disk.join("link")).unwrap();
    let job = |folder: &str| {
        let project = disk.join(folder).join("project");
        if source { queued(project, dst.clone()) } else { queued(item.clone(), project) }
    };
    let id = real_mount_id(&disk);
    {
        let _mounts = iomount::test_hold_body(server_body(&disk, id, "nfs4 nas:/export"));
        assert!(!lands(&mut job("link"), &sub, Duration::from_millis(300)), "the write reached the job's folder");
        assert!(lands(&mut job("direct"), &sub, Duration::from_secs(10)), "a direct job path was never proven");
    }
    let _mounts = iomount::test_hold_body(server_body(&disk, id + 1, "nfs4 nas:/export"));
    assert!(!lands(&mut job("direct"), &beside, Duration::from_millis(300)), "an unproven job path was trusted");
}

#[test]
fn r5_dispatcher_refuses_a_write_behind_a_remote_source_link() { check_dispatcher(true); }

#[test]
fn r5_dispatcher_refuses_a_write_behind_a_remote_destination_link() { check_dispatcher(false); }

#[test]
fn r5_rename_through_a_remote_bind_keeps_every_part_of_the_job_path() {
    let d = TestDir::new("opscope-r5-bind-trail");
    let project = d.dir("elsewhere/project");
    d.dir("real/hop/side");
    d.dir("real/sibling");
    let (dst, local) = (d.dir("dst"), d.dir("local"));
    let disk_b = d.dir("real/hop/disk/project");
    symlink(d.join("elsewhere"), d.join("real/hop/link")).unwrap();
    let linked = d.join("real/hop/link/project");
    let detour = d.join("real/hop/side/../../../elsewhere/project");
    for (dev, fs) in FILESYSTEMS {
        let table = MountTable::parse(&format!(
            "{EXT4}2 1 {dev} / {0}/disk rw - {fs} rw\n\
             3 2 8:1 {0}/real {0}/disk/bind rw - ext4 /dev/vda rw\n\
             4 1 8:2 / {0}/real/hop/disk rw - ext4 /dev/vdb rw\n",
            d.path().display(),
        ));
        let refused = |ops: &Ops, old: &str| {
            let old = d.join("disk/bind").join(old);
            blocks_in(ops, (old.parent().unwrap(), Some(&old), Some("moved"), None), &table)
        };
        walk::set_forbid_probe(Some(d.join("disk")));
        for (label, path, parts) in [
            ("link", &linked, ["hop", "hop/link"]),
            ("detour", &detour, ["hop", "hop/side"]),
            ("disk below", &disk_b, ["hop", "hop/disk"]),
        ] {
            for (end, ops) in [
                ("source", copying(path.clone(), dst.clone())),
                ("destination", copying(local.clone(), path.clone())),
            ] {
                for part in parts {
                    assert!(refused(&ops, part), "{fs}: {label} {end}: {part}");
                }
                assert!(!refused(&ops, "sibling"), "{fs}: {label} {end}: unrelated sibling");
            }
        }
        assert!(!refused(&copying(project.clone(), dst.clone()), "hop"), "{fs}: a job that never enters hop");
        walk::set_forbid_probe(None);
    }
}

#[test]
fn r5_remote_detours_are_refused_before_any_selected_name_is_read() {
    let d = TestDir::new("opscope-r5-detour-work");
    let source = d.dir("s");
    let body = format!("{EXT4}2 1 0:50 / {}/disk rw - nfs4 nas:/export rw\n", d.path().display());
    let table = MountTable::parse(&body);
    let mut ops = make_ops();
    let sources = (0..50_000).map(|i| source.join(format!("selected{i}"))).collect();
    push_job(&mut ops, 1, "copy", State::Running, Some(copy_work(sources, d.dir("dst"), false)));
    let detour = PathBuf::from(format!("{}/{}disk/direct", d.path().display(), "s/../".repeat(500)));
    walk::RESOLVE_CALLS.with(|n| n.set(0));
    LEAF_CHECKS.with(|n| n.set(0));
    let refused = blocks_in(&ops, (&detour, None, Some("fresh"), None), &table);
    let (checks, folders) = (LEAF_CHECKS.with(Cell::get), walk::RESOLVE_CALLS.with(Cell::get));
    println!("{checks} leaf checks and {folders} folders resolved for 500 detours and 50000 names");
    assert_eq!((checks, folders), (0, 1), "leaf checks and folders resolved before the refusal");
    assert!(refused, "a detour before a server is refused");
    assert!(!blocks_in(&ops, (&d.join("disk/direct"), None, Some("fresh"), None), &table), "direct sibling");
}

// A rename during an unrelated copy, on the held folder the worker is given.
fn rename_during_a_job(d: &TestDir, from: &Path, to: &str) -> Result<Entry, crate::error::FleaError> {
    let ops = copying(d.dir("local/a"), d.dir("local/dst"));
    let Ok(Some(admission)) = admit_rename(&ops, &from.exact_text(), to) else {
        panic!("an unrelated remote rename must be admitted");
    };
    let held = admission.pin(from.parent().unwrap()).unwrap_or_else(|()| panic!("the folder did not change"));
    ops::rename_at(from, to, held.path()).map(|(_, steps)| Entry { op: "rename".into(), steps })
}

#[test]
fn r5_webdav_rename_during_a_job_uses_the_copy_fallback() {
    let d = TestDir::new("opscope-r5-webdav");
    gvfsroot::set_test_run_user(Some(d.path()));
    let gvfs = d.dir("1000/gvfs");
    let body = server_body(&gvfs, real_mount_id(&gvfs), "fuse.gvfsd-fuse gvfsd-fuse");
    let _mounts = iomount::test_hold_body(body);
    let dav = d.dir("1000/gvfs/dav:host=slot,ssl=true");
    let sftp = d.dir("1000/gvfs/sftp:host=slot");
    for share in [&dav, &sftp] {
        std::fs::write(share.join("note"), "payload").unwrap();
        std::fs::create_dir_all(share.join("folder/inner")).unwrap();
        std::fs::write(share.join("folder/inner/deep"), "payload").unwrap();
    }
    for name in ["note", "folder"] {
        let read = |root: PathBuf| {
            let at = if name == "note" { root } else { root.join("inner/deep") };
            std::fs::read_to_string(at).ok()
        };
        let (old, new) = (dav.join(name), dav.join("moved"));
        renamecompat::test_fail_renameat2(EIO);
        let entry = rename_during_a_job(&d, &old, "moved").unwrap_or_else(|e| panic!("{name}: {}", e.msg));
        assert_eq!(read(new.clone()).as_deref(), Some("payload"), "{name}");
        assert!(!old.exists(), "{name}: the old name is still there");
        let mut journal = Journal::new();
        journal.push(entry);
        assert_eq!(journal.undo().unwrap(), "rename", "{name}");
        assert_eq!(read(old).as_deref(), Some("payload"), "{name}: undo");
        assert!(!new.exists(), "{name}: undo left the new name");

        let kept = sftp.join(name);
        renamecompat::test_fail_renameat2(EIO);
        assert!(rename_during_a_job(&d, &kept, "moved").is_err(), "{name}: only WebDAV takes the copy");
        assert_eq!(read(kept).as_deref(), Some("payload"), "{name}: sftp keeps its item");
        assert!(!sftp.join("moved").exists());
    }
    gvfsroot::set_test_run_user(None);
}

#[test]
fn r5_remote_rename_during_a_job_can_be_undone_after_a_silence() {
    let d = TestDir::new("opscope-r5-silence");
    let share = d.dir("share");
    let _mounts = iomount::test_hold_body(server_body(&share, real_mount_id(&share), "nfs4 nas:/export"));
    let (from, to) = (d.file("share/before", "payload"), share.join("after"));
    let before = ItemIdentity::inspect(&from).unwrap();
    let mount = share.clone();
    renamecompat::test_force_fallback(true);
    // The look at the new name runs out of time while the server is silent.
    renamecompat::test_before_fallback_link(Some(Box::new(move || iomount::mark_stuck(&mount))));
    let result = rename_during_a_job(&d, &from, "after");
    iomount::clear_stuck(&share);
    assert!(ItemIdentity::inspect(&to).unwrap().same_item(&before), "the rename landed");
    let mut journal = Journal::new();
    journal.push(result.unwrap_or_else(|e| panic!("the rename that landed has no undo: {}", e.msg)));
    assert_eq!(journal.undo().unwrap(), "rename");
    assert_eq!(std::fs::read_to_string(&from).unwrap(), "payload");
    assert!(!to.exists());
}
