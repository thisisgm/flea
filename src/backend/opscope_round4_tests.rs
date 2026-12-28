use super::round2_tests::{blocked, copying, EXT4};
use super::*;
use crate::backend::{iomount, opsdispatch, renamework, testdir::TestDir};
use flea::bytename::ExactText;
use std::os::fd::AsRawFd;
use std::os::unix::fs::symlink;

const FILESYSTEMS: [(&str, &str); 3] = [
    ("0:50", "nfs4 nas:/export"),
    ("0:51", "fuse.sshfs nas:/export"),
    ("8:17", "fuseblk /dev/sdb1"),
];

fn bind_table(d: &TestDir, disk: &str, backing: &str, (dev, fs): (&str, &str)) -> String {
    format!(
        "{EXT4}2 1 {dev} / {disk} rw - {fs} rw\n\
         3 2 8:1 {backing} {disk}/bind rw - ext4 /dev/vda rw\n",
        disk = d.join(disk).display(),
        backing = d.join(backing).display(),
    )
}

fn check_alias_from_remote(fs: (&str, &str)) {
    let d = TestDir::new("opscope-r4-remote-alias");
    let src = d.dir("p/a");
    let dst = d.dir("dst");
    let beside = bind_table(&d, "p/nas", "p/a", fs);
    let elsewhere = bind_table(&d, "other/nas", "p/a", fs);
    let independent = bind_table(&d, "p/nas", "p/b", fs);
    let action = d.join("p/nas/bind/sub");
    let copy = copying(src.clone(), dst.clone());
    walk::set_forbid_probe(Some(d.join("p/nas")));
    assert!(blocked(&copying(dst, src), &action, &beside), "copy target");
    assert!(!blocked(&copy, &action, &independent), "unrelated bind");
    assert!(blocked(&copy, &d.join("other/nas/bind/sub"), &elsewhere), "remote mount elsewhere");
    assert!(blocked(&copy, &action, &beside), "remote mount beside the selected source");
    walk::set_forbid_probe(None);
}

#[test]
fn r4_nfs_bind_beside_source_resolves_both_path_forms() {
    check_alias_from_remote(FILESYSTEMS[0]);
}

#[test]
fn r4_sshfs_bind_beside_source_resolves_both_path_forms() {
    check_alias_from_remote(FILESYSTEMS[1]);
}

#[test]
fn r4_fuseblk_bind_beside_source_resolves_both_path_forms() {
    check_alias_from_remote(FILESYSTEMS[2]);
}

fn check_job_on_local_bind(source: bool) {
    let d = TestDir::new("opscope-r4-bind-job");
    let action = d.dir("real/project/sub");
    let local = d.dir("local");
    let unrelated = d.dir("unrelated");
    let disk = d.join("disk");
    for fs in FILESYSTEMS {
        let body = bind_table(&d, "disk", "real", fs);
        let direct = copying(disk.join("ordinary"), local.clone());
        walk::set_forbid_probe(Some(disk.clone()));
        assert!(!blocked(&direct, &unrelated, &body), "independent disk and direct remote job");
        for item in ["bind/project", "bind/project/sub"] {
            let item = disk.join(item);
            let ops = if source { copying(item, local.clone()) } else { copying(local.clone(), item) };
            assert!(blocked(&ops, &action, &body), "{fs:?}: local backing path");
        }
        walk::set_forbid_probe(None);
    }
}

#[test]
fn r4_job_source_after_remote_boundary_protects_the_local_backing_path() {
    check_job_on_local_bind(true);
}

#[test]
fn r4_job_destination_after_remote_boundary_protects_the_local_backing_path() {
    check_job_on_local_bind(false);
}

#[test]
fn r4_rename_through_remote_bind_protects_the_selected_leaf() {
    let d = TestDir::new("opscope-r4-bind-rename");
    let project = d.dir("real/project");
    let parent = d.join("disk/bind");
    let old = parent.join("project");
    let ops = copying(project, d.dir("dst"));
    walk::set_forbid_probe(Some(d.join("disk")));
    for fs in FILESYSTEMS {
        let table = MountTable::parse(&bind_table(&d, "disk", "real", fs));
        assert!(!blocks_in(&ops, (&parent, None, Some("unrelated"), None), &table));
        assert!(blocks_in(&ops, (&parent, Some(&old), Some("moved"), None), &table), "{fs:?}");
    }
    walk::set_forbid_probe(None);
}

#[test]
fn r4_detour_before_remote_boundary_refuses_admission() {
    let d = TestDir::new("opscope-r4-remote-detour");
    let disk = d.join("disk");
    d.dir("detour");
    let ops = copying(d.dir("local/a"), d.dir("dst"));
    let _body = iomount::test_hold_body(format!(
        "{EXT4}2 1 0:50 / {} rw - nfs4 nas:/export rw\n",
        disk.display(),
    ));
    walk::set_forbid_probe(Some(disk.clone()));
    assert!(!blocks_newfile(&ops, &disk.join("sub").exact_text(), "fresh"));
    assert!(blocks_newfile(&ops, &d.join("detour/../disk/sub").exact_text(), "fresh"));
    walk::set_forbid_probe(None);
}

#[test]
fn r4_idle_autofs_below_destination_allows_an_unrelated_write() {
    let d = TestDir::new("opscope-r4-idle-autofs");
    let home = d.dir("home");
    let nas = home.join("nas");
    let action = d.dir("other");
    d.dir("from");
    let source = d.file("from/file", "data");
    let body = format!(
        "{EXT4}2 1 0:52 / {} rw - autofs systemd-1 rw\n\
         3 1 8:2 / {} rw - ext4 /dev/vdb rw\n\
         4 1 0:52 / {} rw - autofs systemd-1 rw\n",
        nas.display(), action.display(), d.join("alias").display(),
    );
    let copy = copying(source, home.clone());
    walk::set_forbid_probe(Some(nas.clone()));
    assert!(blocked(&copy, &nas.join("sub"), &body), "action on automount");
    assert!(blocked(&copy, &d.join("alias/sub"), &body), "action through automount alias");
    assert!(blocked(&copying(home.clone(), d.dir("dst")), &action, &body), "recursive source contains automount");
    assert!(blocked(&copying(d.dir("from/nas"), home), &action, &body), "incoming item names the automount");
    assert!(!blocked(&copy, &action, &body), "idle automount in copy destination");
    walk::set_forbid_probe(None);
}

fn check_remote_worker(op: &str, wrong_mount: bool) {
    let d = TestDir::new("opscope-r4-remote-worker");
    let disk = d.dir("disk");
    let parent = d.dir("disk/direct");
    let job = d.dir("local/a");
    d.file("disk/direct/old", "remote data");
    d.file("local/a/old", "job data");
    let link = d.join("disk/link");
    symlink(&job, &link).unwrap();
    let fd = std::fs::File::open(&disk).unwrap();
    let info = std::fs::read_to_string(format!("/proc/self/fdinfo/{}", fd.as_raw_fd())).unwrap();
    let id: u32 = info.lines().find_map(|line| line.strip_prefix("mnt_id:")).unwrap().trim().parse().unwrap();
    let root = if id <= 2 { 4 } else { 1 };
    let body = |id| format!(
        "{root} 0 8:1 / / rw - ext4 /dev/vda rw\n\
         {id} {root} 0:50 / {} rw - nfs4 nas:/export rw\n",
        disk.display()
    );
    let dispatch = |out: &mut Vec<u8>, ops: &mut Ops, dir: &Path| {
        renamework::test_request(out, ops, |out, ops| {
            let spelling = dir.exact_text();
            match op {
                "mkdir" => opsdispatch::do_mkdir(out, ops, &spelling, "fresh", None),
                "newfile" => opsdispatch::do_newfile(out, ops, &spelling, "fresh", 11),
                "rename" => opsdispatch::do_rename(out, ops, &dir.join("old").exact_text(), "fresh"),
                _ => unreachable!(),
            }
        });
        assert!(ops.pending.is_empty(), "wait for the worker's final reply");
    };
    let mut ops = copying(job.clone(), d.dir("dst"));
    walk::set_forbid_probe(Some(disk.clone()));
    if wrong_mount {
        let _mounts = iomount::test_hold_body(body(id + 1));
        let mut reply = Vec::new();
        dispatch(&mut reply, &mut ops, &parent);
        assert!(!parent.join("fresh").exists(), "worker wrote to an unverified mount");
        assert!(String::from_utf8(reply).unwrap().contains(parent::CHANGED));
    } else {
        let _mounts = iomount::test_hold_body(body(id));
        let mut reply = Vec::new();
        dispatch(&mut reply, &mut ops, &link);
        assert!(!job.join("fresh").exists(), "{op} changed the job tree");
        assert!(!parent.join("fresh").exists(), "{op} changed the remote tree");
        assert_eq!(std::fs::read_to_string(job.join("old")).unwrap(), "job data");
        assert_eq!(std::fs::read_to_string(parent.join("old")).unwrap(), "remote data");
        assert_eq!(std::fs::read_link(&link).unwrap(), job);
        assert!(String::from_utf8(reply).unwrap().contains(parent::CHANGED));

        dispatch(&mut Vec::new(), &mut ops, &parent);
        assert!(parent.join("fresh").exists(), "{op} refused a direct remote parent");
    }
    walk::set_forbid_probe(None);
}

#[test]
fn r4_worker_mkdir_refuses_a_link_inside_the_remote_mount() {
    check_remote_worker("mkdir", false);
}

#[test]
fn r4_worker_newfile_refuses_a_link_inside_the_remote_mount() {
    check_remote_worker("newfile", false);
}

#[test]
fn r4_worker_rename_refuses_a_link_inside_the_remote_mount() {
    check_remote_worker("rename", false);
}

#[test]
fn r4_worker_refuses_a_replaced_mount() {
    check_remote_worker("newfile", true);
}
