use super::round5_tests::{lands, real_mount_id, server_body};
use super::tests::{archive_work, copy_work, make_ops, push_job, s};
use super::*;
use crate::backend::{actionmanifest::Manifest, actions::Action};
use crate::backend::collide::{Ask, Question};
use crate::backend::jobwork::{SendTransport, Spec, Work};
use crate::backend::opsreq::destdir::test_hook::after_check;
use crate::backend::{gvfsroot, hometrash, iomount, rclonerun, testdir::TestDir, undo::ItemIdentity};
use std::any::Any;
use std::cell::Cell;
use std::os::unix::fs::symlink;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

const NFS: &str = "nfs4 nas:/export";
const SIBLINGS: usize = 500;
const LOCAL_FOLDERS: usize = 1024;

thread_local! {
    static IDENTITY_CHECKS: Cell<usize> = const { Cell::new(0) };
}

// One comparison of a folder's identity with the ones a walk already met.
pub(super) fn identity_check() {
    IDENTITY_CHECKS.with(|n| n.set(n.get() + 1));
}

// A share with real folders behind a mount table entry, beside the local folders its link leads to.
pub(super) struct Server {
    pub(super) d: TestDir,
    pub(super) share: PathBuf,
    _home: TestDir,
    _mounts: Box<dyn Any>,
}

impl Server {
    pub(super) fn new(share: &str, kind: &str) -> Self {
        let (d, home) = (TestDir::new("opscope-r7"), TestDir::new("opscope-r7-home"));
        for (folder, text) in [(format!("{share}/deep"), "server"), ("local/a".into(), "local"), ("from".into(), "new")] {
            d.dir(&format!("{folder}/folder/sub"));
            for file in ["item", "a.zip", "folder/x"] {
                d.file(&format!("{folder}/{file}"), text);
            }
        }
        for folder in ["local/b", "dst/folder"] {
            d.dir(folder);
        }
        let share_at = d.join(share);
        symlink(d.join("local/a"), share_at.join("link")).unwrap();
        let mount = if share == "disk" { share_at.clone() } else { d.join("1000/gvfs") };
        let mounts = iomount::test_hold_body(server_body(&mount, real_mount_id(&mount), kind));
        hometrash::set_test_trash_root(Some(home.join("Trash")));
        gvfsroot::set_test_run_user((share != "disk").then_some(d.path()));
        Self { share: share_at, _home: home, _mounts: Box::new(mounts), d }
    }

    pub(super) fn nfs() -> Self {
        Self::new("disk", NFS)
    }

    // Everything below the local folder the link leads to, to show that a job left it alone.
    pub(super) fn local(&self) -> Vec<(PathBuf, String)> {
        let (mut left, mut found) = (vec![self.d.join("local/a")], Vec::new());
        while let Some(dir) = left.pop() {
            for entry in std::fs::read_dir(dir).unwrap() {
                let at = entry.unwrap().path();
                if at.is_dir() { left.push(at.clone()); }
                found.push((at.clone(), std::fs::read_to_string(&at).unwrap_or_default()));
            }
        }
        found.sort();
        found
    }

    // Puts a link to local/a at the name of the folder the job was proven on, right after the job took that folder.
    pub(super) fn swap_once_taken(&self) {
        let (deep, saved, local) = (self.share.join("deep"), self.share.join("saved"), self.d.join("local/a"));
        after_check(&deep.clone(), 1, move || {
            std::fs::rename(&deep, saved).unwrap();
            symlink(local, deep).unwrap();
        });
    }

    pub(super) fn admits_beside(&self, ops: &mut Ops) -> bool {
        admits(ops, &self.d.join("local/b"))
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        gvfsroot::set_test_run_user(None);
        hometrash::set_test_trash_root(None);
    }
}

// Asks once, after the job's worker has looked at every folder.
pub(super) fn admits(ops: &mut Ops, dir: &Path) -> bool {
    match &ops.live_scope {
        Some((_, scope)) => scope.proof.wait_until_held(),
        None => ops.jobs.rows[0].proof.wait_until_held(),
    };
    let landed = lands(ops, dir, Duration::ZERO);
    let _ = std::fs::remove_file(dir.join("fresh"));
    landed
}

// A job that waits for its target, or one with none that never starts here.
pub(super) fn waiting(work: Work) -> Ops {
    let mut ops = make_ops();
    if work.target().is_some() {
        submit(&mut ops, work);
        return ops;
    }
    let proof = Proof::of(&work, &Arc::new(AtomicBool::new(false)));
    push_job(&mut ops, 1, "job", State::Running, Some(work));
    ops.jobs.rows[0].proof = proof;
    ops
}

pub(super) fn submit(ops: &mut Ops, work: Work) {
    let spec = Spec { kind: "job", label: "", target: work.target() };
    let (flags, tx) = (ops.detached.clone(), ops.tx.clone());
    ops.jobs.submit(&mut Vec::new(), 1, spec, work, &flags, &tx);
}

pub(super) fn live(scope: Option<LiveScope>) -> Ops {
    let mut ops = make_ops();
    let (id, _) = ops.claim_transfer();
    ops.live_scope = scope.map(|scope| (id, scope));
    ops
}

// A merge its asker answered for the folder and the file inside it that have the names now.
pub(super) fn merge(source: PathBuf, to: PathBuf) -> Work {
    let there = to.join(source.file_name().unwrap());
    let pairs = [(source.clone(), there.clone()), (source.join("x"), there.join("x"))];
    let seen = pairs.into_iter().filter_map(|(from, there)| Some((from, ItemIdentity::inspect(&there).ok()?))).collect();
    let question = Question { id: 7, dest: to.clone(), menu: None, fat: None, twins: Default::default(), seen };
    let mut work = copy_work(vec![source], to.clone(), false);
    if let Work::Transfer { policy, .. } = &mut work {
        *policy = Ask::parse(r#"{"collide":"merge","collideId":7,"inner":"keep"}"#).policy(Some(question), &to);
        assert!(policy.is_merge());
    }
    work
}

pub(super) fn send(item: &Path) -> Work {
    Work::Send { peer: "p".into(), name: String::new(), paths: vec![s(item)], request: 0, selection: None, transport: SendTransport::LocalSend }
}

pub(super) fn rclone(item: &Path) -> Work {
    Work::Rclone(rclonerun::Send { remote: "r7".into(), folder: String::new(), paths: vec![s(item)], request: 0, selection: None })
}

pub(super) fn action(items: &[PathBuf]) -> Work {
    let manifest = Manifest { name: "Hold".into(), mime: vec!["*/*".into()], selection: "many".into(), mode: "background".into(), run: vec!["/bin/true".into()] };
    Work::Action { action: Action { id: "action:hold.toml".into(), script: false, manifest }, paths: items.iter().map(|item| s(item)).collect(), selection: None }
}

// Every kind of work on one server folder, as the gate sees it while it runs.
fn every_kind(server: &Server, folder: &str) -> Vec<(&'static str, Ops)> {
    let (at, from, dst) = (server.share.join(folder), server.d.join("from"), server.d.join("dst"));
    let item = at.join("item");
    vec![
        ("merge from", waiting(merge(at.join("folder"), dst.clone()))),
        ("merge into", waiting(merge(from.join("folder"), at.clone()))),
        ("compress from", waiting(archive_work(true, vec![s(&item)], PathBuf::new(), dst.join("p.zip")))),
        ("compress into", waiting(archive_work(true, vec![s(&from.join("item"))], PathBuf::new(), at.join("p.zip")))),
        ("extract from", waiting(archive_work(false, vec![], at.join("a.zip"), dst.join("a")))),
        ("send", waiting(send(&item))),
        ("rclone send", waiting(rclone(&item))),
        ("action", waiting(action(std::slice::from_ref(&item)))),
        ("trash", live(trash_scope(std::slice::from_ref(&item)))),
        ("duplicate", live(duplicate_scope(std::slice::from_ref(&item), &s(&item)))),
        ("shelf copy from", live(transfer_scope(vec![item], dst, false))),
        ("shelf copy into", live(transfer_scope(vec![from.join("item")], at, false))),
    ]
}

fn check_every_kind(share: &str, kind: &str) {
    let server = Server::new(share, kind);
    let mut refused = Vec::new();
    for (name, mut ops) in every_kind(&server, "deep") {
        if !server.admits_beside(&mut ops) {
            refused.push(name);
        }
        assert!(!admits(&mut ops, &server.share.join("deep")), "{kind} {name}: a write in the job's own server folder");
    }
    for (name, mut ops) in every_kind(&server, "link") {
        assert!(!admits(&mut ops, &server.d.join("local/a/folder")), "{kind} {name}: a write where the job's link leads");
    }
    assert!(refused.is_empty(), "{kind}: an unrelated local write was refused beside {refused:?}");
}

#[test]
fn r7_every_job_kind_on_nfs_admits_an_unrelated_local_write() { check_every_kind("disk", NFS); }

#[test]
fn r7_every_job_kind_on_ntfs_3g_admits_an_unrelated_local_write() { check_every_kind("disk", "fuseblk /dev/sdz1"); }

#[test]
fn r7_every_job_kind_on_gvfs_sftp_admits_an_unrelated_local_write() {
    check_every_kind("1000/gvfs/sftp:host=box", "fuse.gvfsd-fuse gvfsd-fuse");
}

#[test]
fn r7_an_action_on_a_mount_root_link_admits_no_write_into_its_target() {
    let server = Server::nfs();
    let link = server.share.join("link");
    let mut ops = waiting(action(std::slice::from_ref(&link)));
    assert!(!admits(&mut ops, &server.d.join("local/a/folder")), "a write in the tree the action was given");
    assert!(!server.admits_beside(&mut ops), "nobody knows where a link on a server leads");
    server.d.file("disk/plain", "server");
    let mut ops = waiting(action(&[server.share.join("plain")]));
    assert!(server.admits_beside(&mut ops), "an item seen to be no link");
    let mut ops = waiting(action(&[server.share.join("plain"), link]));
    assert!(!server.admits_beside(&mut ops), "one link among the items");
}

#[test]
fn r7_queueing_a_job_reads_no_folder_on_the_request_loop() {
    let server = Server::nfs();
    let mut sources: Vec<PathBuf> = (1..LOCAL_FOLDERS).map(|i| server.d.dir(&format!("tree/f{i}")).join("item")).collect();
    symlink(server.share.join("deep"), server.d.join("tree/shortcut")).unwrap();
    sources.insert(0, server.d.join("tree/shortcut/item"));
    let work = copy_work(sources, server.d.join("dst"), false);
    walk::PROBES.with(|n| n.set(0));
    let proof = Proof::of(&work, &Arc::new(AtomicBool::new(false)));
    let probes = walk::PROBES.with(Cell::get);
    println!("{probes} reads on the request loop for {LOCAL_FOLDERS} source folders");
    assert_eq!(probes, 0, "reads on the request loop for {LOCAL_FOLDERS} source folders");
    assert_eq!(proof.wait_until_held(), 1, "the worker found the server folder behind the local link");
}

#[test]
fn r7_real_sibling_folders_cost_one_identity_check_each() {
    let table = MountTable::parse(super::round2_tests::EXT4);
    let d = TestDir::new("opscope-r7-siblings");
    let steps: String = (0..SIBLINGS).map(|i| format!("s{i}/../")).collect();
    (0..SIBLINGS).for_each(|i| drop(d.dir(&format!("s{i}"))));
    IDENTITY_CHECKS.with(|n| n.set(0));
    let Ok(walk::Walk::Local { chain, .. }) = walk::walk_path(&d.join(&steps), &table) else { panic!("a local path") };
    let checks = IDENTITY_CHECKS.with(Cell::get);
    let met = 1 + SIBLINGS + d.path().components().count();
    println!("{checks} identity checks for {} folders", chain.len());
    assert!(chain.len() > SIBLINGS, "every sibling is a folder of its own");
    assert!(checks <= met, "{checks} identity checks for {met} folders met");
}
