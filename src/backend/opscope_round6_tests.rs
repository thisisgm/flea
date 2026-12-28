use super::round5_tests::{lands, queued, real_mount_id, server_body};
use super::tests::{archive_work, copy_work, make_ops, s};
use super::*;
use crate::backend::jobwork::{Spec, Work};
use crate::backend::opsreq::OpMsg;
use crate::backend::{archivework::workhome, iomount, jobevents, testdir::TestDir};
use std::cell::Cell;
use std::os::unix::fs::symlink;
use std::sync::mpsc::channel;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const NFS: &str = "nfs4 nas:/export";
const SOON: Duration = Duration::from_secs(10);
const REFUSED: Duration = Duration::from_millis(300);
const DETOURS: usize = 500;
const SUBMISSIONS: usize = 12;
// The readers sourcereads.rs gives one server.
const READERS: usize = 2;

thread_local! {
    static LOOKS: Cell<usize> = const { Cell::new(0) };
    static DETOUR_CHECKS: Cell<usize> = const { Cell::new(0) };
}

// Counted on the request loop, where a job's look at its servers starts a thread.
pub(super) fn look_started() {
    LOOKS.with(|n| n.set(n.get() + 1));
}

// One comparison of a folder left through ".." with the ones before it.
pub(super) fn detour_check() {
    DETOUR_CHECKS.with(|n| n.set(n.get() + 1));
}

// A server that stops answering below one folder, until the test lets it go.
struct Stall {
    under: PathBuf,
    state: Mutex<(usize, bool)>,
    changed: Condvar,
}

static STALLS: Mutex<Vec<Arc<Stall>>> = Mutex::new(Vec::new());

pub(super) fn suffix_open(path: &Path) {
    let stall = STALLS.lock().unwrap().iter().find(|stall| path.starts_with(&stall.under)).cloned();
    let Some(stall) = stall else { return };
    let mut state = stall.state.lock().unwrap();
    state.0 += 1;
    stall.changed.notify_all();
    while !state.1 {
        state = stall.changed.wait(state).unwrap();
    }
}

struct Stalled(Arc<Stall>);

impl Stalled {
    fn below(under: &Path) -> Self {
        let stall = Arc::new(Stall { under: under.into(), state: Mutex::new((0, false)), changed: Condvar::new() });
        STALLS.lock().unwrap().push(Arc::clone(&stall));
        Self(stall)
    }

    // The lookups blocked in the server now, given a moment to reach at least this many.
    fn outstanding(&self, at_least: usize) -> usize {
        let state = self.0.state.lock().unwrap();
        self.0.changed.wait_timeout_while(state, REFUSED, |state| state.0 < at_least).unwrap().0.0
    }
}

impl Drop for Stalled {
    fn drop(&mut self) {
        self.0.state.lock().unwrap().1 = true;
        self.0.changed.notify_all();
        STALLS.lock().unwrap().retain(|stall| !Arc::ptr_eq(stall, &self.0));
    }
}

fn submit(ops: &mut Ops, id: usize, kind: &str, work: Work) {
    let spec = Spec { kind, label: "", target: work.target() };
    let (flags, tx) = (ops.detached.clone(), ops.tx.clone());
    ops.jobs.submit(&mut Vec::new(), id, spec, work, &flags, &tx);
}

fn check_stage_name(source: bool) {
    let d = TestDir::new("opscope-r6-stage-name");
    let (a, sub, beside) = (d.dir("local/a"), d.dir("local/a/project/sub"), d.dir("local/b"));
    let (disk, dst, item) = (d.dir("disk"), d.dir("dst"), d.dir("from/item"));
    let stage = disk.join(".flea-work-user");
    let job = || if source { queued(stage.join("project"), dst.clone()) } else { queued(item.clone(), stage.clone()) };
    let id = real_mount_id(&disk);
    symlink(&a, &stage).unwrap();
    {
        let _mounts = iomount::test_hold_body(server_body(&disk, id, NFS));
        assert!(!lands(&mut job(), &sub, REFUSED), "the write reached the job's folder");
    }
    std::fs::remove_file(&stage).unwrap();
    d.dir("disk/.flea-work-user/project");
    {
        // The table names another mount, so nothing about this real folder can be checked.
        let _mounts = iomount::test_hold_body(server_body(&disk, id + 1, NFS));
        assert!(!lands(&mut job(), &beside, REFUSED), "a folder was trusted for its name");
    }
    let _mounts = iomount::test_hold_body(server_body(&disk, id, NFS));
    assert!(lands(&mut job(), &beside, SOON), "a real folder with this name is like any other");
}

#[test]
fn r6_source_folder_named_like_a_stage_is_checked_like_any_other() { check_stage_name(true); }

#[test]
fn r6_destination_named_like_a_stage_is_checked_like_any_other() { check_stage_name(false); }

#[test]
fn r6_only_the_archive_jobs_own_stage_is_exempt() {
    let d = TestDir::new("opscope-r6-own-stage");
    let (sub, beside) = (d.dir("local/a/project/sub"), d.dir("local/b"));
    let disk = d.dir("disk");
    let item = d.file("disk/item", "data");
    symlink(d.join("local/a"), disk.join(".flea-work-user")).unwrap();
    let _mounts = iomount::test_hold_body(server_body(&disk, real_mount_id(&disk), NFS));
    let archive = |sources: Vec<String>, dir: &Path, wait| {
        let mut ops = make_ops();
        submit(&mut ops, 1, "compress", archive_work(true, sources, PathBuf::new(), disk.join("pack.zip")));
        let _slot = workhome::track_slot(Arc::clone(&ops.jobs.rows[0].work_dir));
        let work = workhome::work_for(&disk, "arc", "archive", "pack.zip", || 1).unwrap();
        assert_eq!(work.dir.parent(), Some(disk.as_path()));
        assert!(blocks_newfile(&ops, &s(&work.dir), "extra"), "the stage itself is the job's");
        lands(&mut ops, dir, wait)
    };
    assert!(archive(vec![s(&item)], &beside, SOON), "an archive on a server refused an unrelated write");
    let linked = s(&disk.join(".flea-work-user/project"));
    assert!(!archive(vec![s(&item), linked], &sub, REFUSED), "a source was taken for the job's own stage");
}

// Swaps a proven folder for a link into local/a while the job waits, then lets the job run.
fn check_swapped_ancestor(source: bool) {
    let d = TestDir::new("opscope-r6-swap");
    let (sub, beside, disk) = (d.dir("local/a/project/sub"), d.dir("local/b"), d.dir("disk"));
    let project = d.dir("disk/direct/project");
    d.dir("disk/direct/project/sub");
    d.file("disk/direct/project/sub/server", "server");
    d.file("local/a/project/sub/local", "local");
    let (dst, item) = (d.dir("dst"), d.dir("from/item"));
    let _mounts = iomount::test_hold_body(server_body(&disk, real_mount_id(&disk), NFS));
    let (tx, answers) = channel();
    let mut ops = Ops::new(tx);
    let (from, to) = if source { (project, dst.clone()) } else { (item, project) };
    submit(&mut ops, 1, "copy", copy_work(vec![from.clone()], to.clone(), false));
    assert!(lands(&mut ops, &beside, SOON), "the direct folder was never proven");

    std::fs::rename(disk.join("direct"), disk.join("saved")).unwrap();
    symlink(d.join("local/a"), disk.join("direct")).unwrap();
    let wrote = lands(&mut ops, &sub, REFUSED);
    ops.jobs.rows[0].prepared = true;
    let (flags, tx) = (ops.detached.clone(), ops.tx.clone());
    ops.jobs.advance(&mut Vec::new(), &flags, &tx);
    let (ok, steps) = loop {
        match answers.recv_timeout(SOON).expect("the copy never finished") {
            OpMsg::TransferDone { ok, entry, .. } => break (ok, entry.steps),
            _ => continue,
        }
    };
    let (touched, server) = if source {
        (dst.join("project/sub/local").exists(), dst.join("project/sub/server"))
    } else {
        (d.join("local/a/project/item").exists(), disk.join("saved/project/item"))
    };
    assert!(!(wrote && touched), "the write and the copy met in one local folder");
    assert!(!touched, "the copy followed the new link");
    assert!(server.exists(), "the copy left the folder it was proven on");
    assert_eq!(ok, 1);
    let landed = to.join(from.file_name().unwrap());
    assert!(
        matches!(&steps[..], [crate::backend::undo::Step::Copied { from: was, to: now, .. }] if *was == from && *now == landed),
        "undo names the folders as the job did",
    );
}

#[test]
fn r6_source_proof_stays_with_the_folder_the_copy_reads() { check_swapped_ancestor(true); }

#[test]
fn r6_destination_proof_stays_with_the_folder_the_copy_writes() { check_swapped_ancestor(false); }

#[test]
fn r6_missing_server_folder_proves_nothing() {
    let d = TestDir::new("opscope-r6-missing");
    let (beside, disk, item) = (d.dir("local/b"), d.dir("disk"), d.dir("from/item"));
    d.file("disk/file", "data");
    let _mounts = iomount::test_hold_body(server_body(&disk, real_mount_id(&disk), NFS));
    for late in ["later/project", "file/project"] {
        let mut ops = queued(item.clone(), disk.join(late));
        assert!(!lands(&mut ops, &beside, REFUSED), "{late}: another program can still put a link there");
    }
}

// A second folder on another real mount, so both servers of one table can pass the worker's own check.
fn elsewhere(first: u32) -> TestDir {
    let other = |root: &&str| Path::new(root).is_dir() && real_mount_id(Path::new(root)) != first;
    let root = ["/dev/shm", "/var/tmp", "/tmp"].iter().find(|root| other(root)).expect("a second mount");
    TestDir::new_in("opscope-r6-healthy", Path::new(root))
}

#[test]
fn r6_cancelled_copies_from_a_stalled_share_leave_a_fixed_number_of_lookups() {
    let d = TestDir::new("opscope-r6-stall");
    let (disk, dst, beside) = (d.dir("disk"), d.dir("dst"), d.dir("local/b"));
    d.dir("disk/deep/project");
    let id = real_mount_id(&disk);
    let healthy = elsewhere(id);
    healthy.dir("share/deep/project");
    let share = healthy.join("share");
    let other = real_mount_id(&share);
    let body = format!("{}{other} {} 0:77 / {} rw - fuse.sshfs box:/media rw\n",
        server_body(&disk, id, NFS), if id == 1 { 2 } else { 1 }, share.display());
    let _mounts = iomount::test_hold_body(body);
    let stalled = Stalled::below(&disk);
    let mut ops = make_ops();
    for job in 1..=SUBMISSIONS {
        submit(&mut ops, job, "copy", copy_work(vec![disk.join("deep/project")], dst.clone(), false));
        stalled.outstanding(job.min(READERS));
        for op in ["cancel", "dismiss"] {
            jobevents::request(&mut Vec::new(), &mut ops, &format!(r#"{{"c":"jobs","op":"{op}","id":{job}}}"#));
        }
        assert!(ops.jobs.rows.is_empty(), "the job is gone while its lookup waits");
    }
    let blocked = stalled.outstanding(READERS + 1);
    let started = Instant::now();
    let mut ops = queued(share.join("deep/project"), dst);
    let answered = lands(&mut ops, &beside, SOON);
    println!("{blocked} lookups outstanding after {SUBMISSIONS} cancelled copies; the healthy share answered in {:?}", started.elapsed());
    assert!(answered, "the healthy share waited for the stalled one");
    assert_eq!(blocked, READERS, "lookups outstanding on the stalled share");
}

#[test]
fn r6_local_job_starts_no_look_at_a_server() {
    let d = TestDir::new("opscope-r6-local");
    let (disk, item, beside) = (d.dir("disk"), d.dir("from/item"), d.dir("local/b"));
    d.dir("disk/deep");
    let _mounts = iomount::test_hold_body(server_body(&disk, real_mount_id(&disk), NFS));
    let looks = || LOOKS.with(Cell::take);
    looks();
    let mut ops = queued(item.clone(), d.dir("dst"));
    assert_eq!(looks(), 0, "a job with no folder on a server");
    assert!(lands(&mut ops, &beside, SOON), "an unrelated write beside a local job");
    queued(item.clone(), disk.clone());
    assert_eq!(looks(), 0, "a mount root needs no look");
    queued(item, disk.join("deep"));
    assert_eq!(looks(), 1, "a folder below the mount root");
}

#[test]
fn r6_distinct_detours_cost_one_check_each() {
    let table = MountTable::parse(super::round2_tests::EXT4);
    let d = TestDir::new("opscope-r6-detours");
    let steps: String = (0..DETOURS).map(|i| format!("s{i}/../")).collect();
    DETOUR_CHECKS.with(|n| n.set(0));
    let Ok(walk::Walk::Local { detours, .. }) = walk::walk_path(&d.join(&steps), &table) else { panic!("a local path") };
    let checks = DETOUR_CHECKS.with(Cell::get);
    println!("{checks} checks for {DETOURS} distinct detours");
    assert_eq!(detours.len(), DETOURS);
    assert!(checks <= DETOURS, "{checks} checks for {DETOURS} distinct detours");
}
