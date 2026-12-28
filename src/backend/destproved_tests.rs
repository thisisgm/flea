use super::*;
use crate::backend::collide::{Ask, Question};
use crate::backend::jobs::Jobs;
use crate::backend::jobwork::{Spec, Work};
use crate::backend::opscancel::DetachedJobs;
use crate::backend::undo::{ItemIdentity, Journal, Step};
use crate::backend::{iomount, testdir::TestDir};
use std::os::fd::AsRawFd;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

const SOON: Duration = Duration::from_secs(10);

// A share at d/disk in the mount table alone, on the mount the test folder really is on.
fn share(d: &TestDir) -> impl Drop + use<> {
    iomount::test_hold_body(table(d, "nfs4 nas:/export"))
}

fn table(d: &TestDir, kind: &str) -> String {
    let disk = d.dir("disk");
    let held = std::fs::File::open(&disk).unwrap();
    let info = std::fs::read_to_string(format!("/proc/self/fdinfo/{}", held.as_raw_fd())).unwrap();
    let id: u32 = info.lines().find_map(|line| line.strip_prefix("mnt_id:")).unwrap().trim().parse().unwrap();
    let root = if id == 1 { 2 } else { 1 };
    format!("{root} 0 8:1 / / rw - ext4 /dev/vda rw\n{id} {root} 0:50 / {} rw - {kind} rw\n", disk.display())
}

struct Queue {
    jobs: Jobs,
    flags: DetachedJobs,
    tx: Sender<OpMsg>,
    answers: Receiver<OpMsg>,
}

// Queues the transfer and waits until its folders are held, which the job's view then takes.
fn queue(work: Work) -> Queue {
    let (tx, answers) = channel();
    let mut queue = Queue { jobs: Jobs::default(), flags: DetachedJobs::new(), tx, answers };
    let spec = Spec { kind: "copy", label: "", target: work.target() };
    queue.jobs.submit(&mut Vec::new(), 1, spec, work, &queue.flags, &queue.tx);
    queue
}

impl Queue {
    fn run(&mut self) -> Vec<OpMsg> {
        self.jobs.rows[0].prepared = true;
        self.jobs.advance(&mut Vec::new(), &self.flags, &self.tx);
        let mut said = Vec::new();
        loop {
            let answer = self.answers.recv_timeout(SOON).expect("the transfer never finished");
            let done = matches!(answer, OpMsg::TransferDone { .. });
            if !matches!(answer, OpMsg::JobReady { .. }) {
                said.push(answer);
            }
            if done {
                return said;
            }
        }
    }
}

fn transfer(moving: bool, paths: &[PathBuf], dest: &Path, policy: Policy) -> Work {
    Work::Transfer {
        moving,
        paths: paths.iter().map(|path| path.exact_text().into_owned()).collect(),
        dest: dest.to_path_buf(),
        selection: None,
        destination: None,
        policy,
    }
}

fn open_below(root: &Path) -> usize {
    let fds = std::fs::read_dir("/proc/self/fd").unwrap();
    fds.flatten().filter(|fd| std::fs::read_link(fd.path()).is_ok_and(|at| at.starts_with(root))).count()
}

#[test]
fn a_move_between_held_folders_lands_reports_and_undoes_by_name() {
    let d = TestDir::new("proved-move");
    let _share = share(&d);
    let (from, to) = (d.dir("disk/deep/from"), d.dir("disk/deep/to"));
    let files = [d.file("disk/deep/from/a", "a"), d.file("disk/deep/from/b", "b")];
    d.file("disk/deep/to/b", "there already");
    let mut queue = queue(transfer(true, &files, &to, Policy::default()));
    let mut said = queue.run();
    assert_eq!(open_below(&d.join("disk")), 0, "the drive can be ejected once the done line is out");
    let Some(OpMsg::TransferDone { ok, failed, entry, retry, .. }) = said.pop() else { panic!("a done line") };
    assert_eq!((ok, failed), (1, 1));
    assert_eq!(retry.iter().map(|(path, _)| path.clone()).collect::<Vec<_>>(), [files[1].clone()]);
    assert!(matches!(&entry.steps[..], [Step::Moved { from: was, to: now, .. }] if *was == files[0] && *now == to.join("a")));
    let errors: Vec<&String> = said.iter().filter_map(|answer| match answer {
        OpMsg::Item { ok: false, err, .. } => Some(err),
        _ => None,
    }).collect();
    assert_eq!(errors.len(), 1);
    assert!(!errors[0].contains("/proc/"), "{}", errors[0]);
    let mut journal = Journal::new();
    journal.push(entry);
    assert_eq!(journal.undo().unwrap(), "move");
    assert_eq!(std::fs::read_to_string(from.join("a")).unwrap(), "a");
}

#[test]
fn an_answered_collision_still_covers_a_source_in_a_held_folder() {
    let d = TestDir::new("proved-collide");
    let _share = share(&d);
    d.dir("disk/deep");
    let (source, dest) = (d.file("disk/deep/a", "new"), d.dir("dst"));
    let there = d.file("dst/a", "old");
    let question = Question {
        id: 7, dest: dest.clone(), menu: None, fat: None, twins: Default::default(),
        seen: [(source.clone(), ItemIdentity::inspect(&there).unwrap())].into(),
    };
    let policy = Ask::parse(r#"{"collide":"skip","collideId":7}"#).policy(Some(question), &dest);
    let mut said = queue(transfer(false, &[source], &dest, policy)).run();
    let Some(OpMsg::TransferDone { ok, failed, skipped, .. }) = said.pop() else { panic!("a done line") };
    assert_eq!((ok, failed, skipped), (0, 0, 1));
    assert_eq!(std::fs::read_to_string(there).unwrap(), "old");
}

#[test]
fn a_shown_destination_that_is_not_the_held_folder_takes_nothing() {
    let d = TestDir::new("proved-shown");
    let _share = share(&d);
    let (dest, item) = (d.dir("disk/deep/to"), d.file("item", "data"));
    let shown = Selected::inspect(&dest.exact_text()).unwrap();
    for swapped in [false, true] {
        if swapped {
            std::fs::rename(&dest, d.join("disk/deep/shown")).unwrap();
            d.dir("disk/deep/to");
        }
        let mut work = transfer(false, std::slice::from_ref(&item), &dest, Policy::default());
        if let Work::Transfer { destination, .. } = &mut work {
            *destination = Some(shown.clone());
        }
        let mut queue = queue(work);
        // Held first, so the name can lead back to the shown folder before the transfer starts.
        assert_eq!(queue.jobs.rows[0].proof.wait_until_held(), 1);
        if swapped {
            std::fs::rename(&dest, d.join("disk/deep/other")).unwrap();
            std::fs::rename(d.join("disk/deep/shown"), &dest).unwrap();
            std::fs::remove_file(dest.join("item")).unwrap();
        }
        let mut said = queue.run();
        let Some(OpMsg::TransferDone { ok, failed, .. }) = said.pop() else { panic!("a done line") };
        assert_eq!((ok, failed), if swapped { (0, 1) } else { (1, 0) }, "swapped: {swapped}");
        assert_eq!(dest.join("item").exists(), !swapped);
    }
    assert!(!d.join("disk/deep/other/item").exists());
}

#[test]
fn a_waiting_job_lets_its_folders_go_when_it_is_cancelled_or_refused() {
    let d = TestDir::new("proved-cancel");
    let _share = share(&d);
    let (dest, item) = (d.dir("disk/deep/to"), d.file("item", "data"));
    for refused in [false, true] {
        let mut queue = queue(transfer(false, std::slice::from_ref(&item), &dest, Policy::default()));
        assert_eq!(queue.jobs.rows[0].proof.wait_until_held(), 1);
        assert_eq!(open_below(&dest), 1);
        if refused {
            queue.jobs.rows[0].refuse("no room");
        } else {
            queue.jobs.rows[0].cancel.store(true, Ordering::Relaxed);
            queue.jobs.advance(&mut Vec::new(), &queue.flags, &queue.tx);
        }
        assert_eq!(open_below(&dest), 0, "refused: {refused}");
    }
}

fn names(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    entries.flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect()
}

// Replaces one item below a server folder, on this thread, and answers where the old one went.
fn check_replace(kind: &str, folder: bool) {
    // The home Trash is on another filesystem, as it is for a real server.
    let (d, home) = (TestDir::new("proved-replace"), TestDir::new_in("proved-replace-home", Path::new("/dev/shm")));
    assert!(!d.path().starts_with("/dev/shm"));
    let body = table(&d, kind);
    let to = d.dir("disk/deep/to");
    let there = to.join("report");
    let content = if folder { d.dir("disk/deep/to/report").join("inside") } else { there.clone() };
    std::fs::write(&content, "old").unwrap();
    let source = d.dir("from").join("report");
    std::fs::write(&source, "new").unwrap();
    let _share = iomount::test_hold_body(body.clone());
    crate::backend::topdirtrash::test_set_mount_body(Some(body));
    crate::backend::topdirtrash::test_set_mount_options(Some([String::new(), String::new()]));
    crate::backend::hometrash::set_test_trash_root(Some(home.join("Trash")));
    let question = Question {
        id: 7, dest: to.clone(), menu: None, fat: None, twins: Default::default(),
        seen: [(source.clone(), ItemIdentity::inspect(&there).unwrap())].into(),
    };
    let policy = Ask::parse(r#"{"collide":"replace","collideId":7}"#).policy(Some(question), &to);
    let work = transfer(false, std::slice::from_ref(&source), &to, policy);
    let cancel = Arc::new(AtomicBool::new(false));
    let proof = Proof::of(&work, &cancel);
    assert_eq!(proof.wait_until_held(), 1, "the destination is held");
    let Work::Transfer { paths, dest, policy, .. } = work else { panic!("a transfer") };
    let (tx, answers) = channel();
    let checks = TransferChecks { selection: None, destination: None, collision: policy };
    run_transfer(1, false, paths, dest, cancel, tx, checks, proof);
    let Some(OpMsg::TransferDone { ok, failed, entry, .. }) = answers.try_iter().last() else { panic!("a done line") };
    assert_eq!((ok, failed), (1, 0), "{kind}");
    assert_eq!(std::fs::read_to_string(&there).unwrap(), "new");
    let trash = d.join(&format!("disk/.Trash-{}/files", crate::backend::manifestdir::current_uid()));
    let kept = names(&trash);
    assert!(matches!(&kept[..], [name] if name.starts_with("report")), "{kind}, folder: {folder}: the old item belongs in the server's own Trash, which holds {kept:?}");
    assert!(names(&home.join("Trash/files")).is_empty(), "{kind}, folder: {folder}: nothing is copied off the server");
    let old = if folder { trash.join(&kept[0]).join("inside") } else { trash.join(&kept[0]) };
    assert_eq!(std::fs::read_to_string(old).unwrap(), "old");
    let mut journal = Journal::new();
    journal.push(entry);
    assert_eq!(journal.undo().unwrap(), "copy");
    assert_eq!(std::fs::read_to_string(content).unwrap(), "old", "undo returns it");
    crate::backend::topdirtrash::test_set_mount_body(None);
    crate::backend::topdirtrash::test_set_mount_options(None);
    crate::backend::hometrash::set_test_trash_root(None);
}

#[test]
fn r7_replace_of_a_folder_on_nfs_uses_the_servers_own_trash() { check_replace("nfs4 nas:/export", true); }

#[test]
fn r7_replace_of_a_small_file_on_nfs_uses_the_servers_own_trash() { check_replace("nfs4 nas:/export", false); }

#[test]
fn r7_replace_of_a_folder_on_sshfs_uses_the_servers_own_trash() { check_replace("fuse.sshfs box:/media", true); }

#[test]
fn r7_replace_of_a_small_file_on_sshfs_uses_the_servers_own_trash() { check_replace("fuse.sshfs box:/media", false); }
