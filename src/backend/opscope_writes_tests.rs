use super::round2_tests::at_handoff;
use super::tests::{archive_work, copy_work, push_job, s};
use super::*;
use crate::backend::collide::Ask;
use crate::backend::jobwork::{SendTransport, Work};
use crate::backend::opsdispatch::{
    do_permissions_batch, do_undo, report_op, request_menu_action, start_duplicate, start_link, start_redo, start_trash,
    start_transfer, test_hold_link,
};
use crate::backend::opsreq::OpMsg;
use crate::backend::undo::{copied, Entry, ItemIdentity, Step};
use crate::backend::{hometrash, testdir::TestDir, trash};
use crate::json::{field_bool, field_str, field_usize};
use std::os::unix::fs::{symlink, PermissionsExt};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

pub(super) const WRITES: [&str; 5] = ["trash", "delete", "duplicate", "link", "permissions"];
pub(super) const SOON: Duration = Duration::from_secs(10);
const CHILD: &str = "FLEA_TEST_WRITES_ROOT";

// This thread's home Trash, inside the test's own folder.
pub(super) struct TrashRoot;

impl TrashRoot {
    pub(super) fn set(root: PathBuf) -> Self {
        hometrash::set_test_trash_root(Some(root));
        Self
    }
}

impl Drop for TrashRoot {
    fn drop(&mut self) {
        hometrash::set_test_trash_root(None);
    }
}

// The folders of a named file come with it.
pub(super) fn file(d: &TestDir, name: &str) -> PathBuf {
    std::fs::create_dir_all(d.join(name).parent().unwrap()).unwrap();
    d.file(name, name)
}

pub(super) struct Beside {
    pub(super) ops: Ops,
    pub(super) rx: Receiver<OpMsg>,
}

impl Beside {
    pub(super) fn job(work: Option<Work>) -> Self {
        let (tx, rx) = channel();
        let mut ops = Ops::new(tx);
        let id = ops.claim_id();
        push_job(&mut ops, id, "copy", State::Running, work);
        Self { ops, rx }
    }

    pub(super) fn copy(from: &Path, to: &Path) -> Self {
        Self::job(Some(copy_work(vec![from.to_path_buf()], to.to_path_buf(), true)))
    }

    // A menu answer that comes back beside the loop.
    fn menu(&mut self, op: &str, paths: Vec<String>) -> String {
        request_menu_action(&mut Vec::new(), &mut self.ops, format!(r#"{{"c":"menuaction","op":"{op}","id":6}}"#), paths, None);
        loop {
            let OpMsg::Meta { line } = self.rx.recv_timeout(SOON).expect("the menu answers") else { continue };
            if field_str(&line, "op").as_deref() == Some(op) {
                assert!(field_bool(&line, "ok"), "{line}");
                return line;
            }
        }
    }

    // Everything a request answers at once; what its worker does comes through finish.
    pub(super) fn start(&mut self, write: &str, items: &[&Path], dest: &Path) -> String {
        let named: Vec<String> = items.iter().map(|item| s(item)).collect();
        let modes = vec!["600".into(); named.len()];
        let mut out = Vec::new();
        if write == "delete" {
            self.menu("snapshot", named.clone());
        }
        let ops = &mut self.ops;
        match write {
            "trash" => start_trash(&mut out, ops, named, 0, 0),
            "delete" => request_menu_action(&mut out, ops, r#"{"c":"menuaction","op":"delete","id":6,"token":1}"#.into(), vec![], None),
            "duplicate" => start_duplicate(&mut out, ops, &named[0], 0),
            "link" => start_link(&mut out, ops, "relative", named, &s(dest), Ask::default()),
            _ => drop(do_permissions_batch(&mut out, ops, named, modes, 1)),
        }
        String::from_utf8(out).unwrap()
    }

    pub(super) fn refuses(&mut self, write: &str, item: &Path, dest: &Path) {
        let said = self.start(write, &[item], dest);
        assert!(said.contains("already running"), "{write} {}: {said}", item.display());
        assert!(self.ops.live.running().is_none(), "a refused {write} takes no slot");
        assert!(self.ops.pending.is_empty() && self.ops.journal.is_empty(), "a refused {write} starts nothing");
    }

    pub(super) fn finish(&mut self, trashed: Option<Entry>) -> String {
        let (mut out, mut trashed) = (Vec::new(), trashed);
        while self.ops.live.running().is_some() || !self.ops.pending.is_empty() || self.ops.journal.deferred.is_some() {
            let mut msg = self.rx.recv_timeout(SOON).expect("the write ends");
            if let OpMsg::Trashed { entry, ok, failed, .. } = &mut msg && let Some(moved) = trashed.take() {
                (*entry, *ok, *failed) = (moved, 1, 0);
            }
            report_op(&mut out, &mut self.ops, msg);
        }
        String::from_utf8(out).unwrap()
    }

    // Only this thread has the test's Trash, so it moves the item at the handoff and the worker finds it gone.
    pub(super) fn trash(&mut self, item: &Path) -> String {
        let (sent, moved) = channel();
        let gone = item.to_path_buf();
        at_handoff(move || sent.send(trash::trash(&[gone])).unwrap());
        let said = self.start("trash", &[item], item);
        assert!(said.contains(r#""t":"trashstarted""#), "{said}");
        let (moved, failed, why) = moved.recv().unwrap();
        assert_eq!((moved.len(), failed), (1, 0), "{why}");
        let steps = moved.into_iter().map(Step::Trashed).collect();
        said + &self.finish(Some(Entry { op: "trash".into(), steps }))
    }

    fn delete(&mut self, item: &Path) -> String {
        self.menu("snapshot", vec![s(item)]);
        let token = field_usize(&self.menu("prepareDelete", vec![]), "token").unwrap();
        let mut out = Vec::new();
        let line = format!(r#"{{"c":"menuaction","op":"delete","id":6,"token":{token}}}"#);
        request_menu_action(&mut out, &mut self.ops, line, vec![], None);
        assert!(out.is_empty(), "{}", String::from_utf8_lossy(&out));
        self.finish(None)
    }

    pub(super) fn undo(&mut self) -> String {
        let mut out = Vec::new();
        do_undo(&mut out, &mut self.ops);
        String::from_utf8(out).unwrap()
    }

    // Ends the job as a copy that landed its one file.
    pub(super) fn land_copy(&mut self, source: &Path, landed: &Path) {
        std::fs::copy(source, landed).unwrap();
        let step = copied(source, landed, ItemIdentity::inspect(source).unwrap()).unwrap();
        let done = OpMsg::TransferDone {
            id: self.ops.jobs.rows[0].id, ok: 1, failed: 0, skipped: 0, cancelled: false, retry: Vec::new(), durable: true,
            entry: Entry { op: "copy".into(), steps: vec![step] }, note: String::new(), refused: Default::default(),
        };
        report_op(&mut Vec::new(), &mut self.ops, done);
        assert_eq!(self.ops.jobs.unfinished(), 0);
    }

    fn redo(&mut self) -> String {
        let mut out = Vec::new();
        start_redo(&mut out, &mut self.ops);
        String::from_utf8(out).unwrap()
    }
}

// Runs the test again with its delete records in a marked folder of its own, and hands that folder to the second run.
fn isolated(name: &str) -> Option<PathBuf> {
    if let Some(root) = std::env::var_os(CHILD) {
        let root = PathBuf::from(root);
        assert!(root.is_absolute() && root.join(".flea-test-sandbox").is_file());
        return Some(root);
    }
    let root = TestDir::new("opscope-writes-state");
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &format!("{}::{name}", module_path!().split_once("::").unwrap().1), "--nocapture"])
        .env(CHILD, root.path())
        .env("XDG_STATE_HOME", root.dir("state"))
        .status()
        .unwrap();
    assert!(result.success(), "{name} failed in its own folder");
    None
}

#[test]
fn every_write_lands_beside_a_job_it_cannot_touch() {
    if isolated("every_write_lands_beside_a_job_it_cannot_touch").is_none() {
        return;
    }
    let d = TestDir::new("opscope-writes-beside");
    let _trash = TrashRoot::set(d.dir("trash"));
    let (src, dst, links) = (file(&d, "src/a.zip"), d.dir("dst"), d.dir("links"));
    let send = || Work::Send { peer: "p".into(), name: String::new(), paths: vec![s(&src)], request: 0, selection: None, transport: SendTransport::LocalSend };
    let jobs: [(&str, Work); 5] = [
        ("copy", copy_work(vec![src.clone()], dst.clone(), false)),
        ("move", copy_work(vec![src.clone()], dst.clone(), true)),
        ("compress", archive_work(true, vec![s(&src)], PathBuf::new(), dst.join("p.zip"))),
        ("extract", archive_work(false, vec![], src.clone(), dst.join("a"))),
        ("send", send()),
    ];
    for (kind, work) in jobs {
        let mut beside = Beside::job(Some(work));
        for write in WRITES {
            let item = file(&d, &format!("other/{kind}-{write}.txt"));
            let said = match write {
                "trash" => beside.trash(&item),
                "delete" => beside.delete(&item),
                _ => beside.start(write, &[&item], &links) + &beside.finish(None),
            };
            assert!(said.contains(r#""ok":true"#) || said.contains(r#""ok":1"#), "{kind} {write}: {said}");
            assert_eq!(item.exists(), !matches!(write, "trash" | "delete"), "{kind} {write}");
            let job = &beside.ops.jobs.rows[0];
            assert!(job.state == State::Running && job.bytes == 0 && job.file.is_empty(), "{write} left the {kind} alone");
            assert!(!job.cancel.load(Ordering::Relaxed) && !job.cancelled, "{write} left the {kind} running");
        }
        assert!(d.join(&format!("other/{kind}-duplicate copy.txt")).exists());
        assert!(links.join(format!("{kind}-link.txt")).is_symlink());
        let mode = d.join(&format!("other/{kind}-permissions.txt")).metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[test]
fn every_write_refuses_what_a_job_reads_or_fills() {
    let d = TestDir::new("opscope-writes-owned");
    let _trash = TrashRoot::set(d.dir("trash"));
    let (tree, inner) = (d.join("top/tree"), file(&d, "top/tree/in.txt"));
    let (dst, landed, links) = (d.join("to/dst"), file(&d, "to/dst/landed.txt"), d.dir("links"));
    let away = d.dir("away");
    std::fs::hard_link(&inner, away.join("hard.txt")).unwrap();
    for (to, name) in [(&d.join("top"), "via"), (&tree, "to-tree"), (&inner, "to-file"), (&dst, "to-dst"), (&away.join("to-tree"), "twice")] {
        symlink(to, away.join(name)).unwrap();
    }
    let owned = [
        ("source", tree.clone()), ("inside the source", d.dir("top/tree/deep")), ("above the source", d.join("top")),
        ("target", dst.clone()), ("inside the target", landed), ("above the target", d.join("to")),
        ("source behind a link", away.join("via/tree")), ("link to the source", away.join("to-tree")),
        ("link to a file of the source", away.join("to-file")), ("link to the target", away.join("to-dst")),
        ("link to a link", away.join("twice")), ("hard link to a file of the source", away.join("hard.txt")),
    ];
    for state in [State::Running, State::Waiting] {
        for (what, item) in &owned {
            for write in WRITES {
                println!("{write}: {what}");
                let mut beside = Beside::copy(&tree, &dst);
                beside.ops.jobs.rows[0].state = state;
                beside.refuses(write, item, &links);
            }
        }
    }
    let free = file(&d, "free/f.txt");
    for write in WRITES {
        Beside::job(None).refuses(write, &free, &links);
    }
    assert!(owned.iter().all(|(_, item)| item.exists()));
}

#[test]
fn a_delete_never_follows_a_folder_swapped_after_the_gate() {
    if isolated("a_delete_never_follows_a_folder_swapped_after_the_gate").is_none() {
        return;
    }
    let d = TestDir::new("opscope-writes-delete");
    let (a, b, saved) = (d.join("a"), d.join("b"), d.join("saved"));
    let item = file(&d, "b/x.txt");
    file(&d, "a/x.txt");
    let mut beside = Beside::copy(&a, &d.dir("dst"));
    let kept = saved.join("x.txt");
    at_handoff(move || {
        std::fs::rename(&b, saved).unwrap();
        std::fs::rename(a, b).unwrap();
    });
    let said = beside.delete(&item);
    assert!(said.contains("changed while another job runs"), "{said}");
    assert!(item.exists() && kept.exists());
}

#[test]
fn one_write_at_a_time_runs_beside_a_job() {
    let d = TestDir::new("opscope-writes-slot");
    let _trash = TrashRoot::set(d.dir("trash"));
    let (src, dst, links) = (file(&d, "src/a.txt"), d.dir("dst"), d.dir("links"));
    let (first, free) = (file(&d, "other/first.txt"), file(&d, "other/free.txt"));
    let mut beside = Beside::copy(&src, &dst);
    let (release, started) = test_hold_link(&links);
    assert_eq!(beside.start("link", &[&first], &links), "");
    started.recv_timeout(SOON).expect("the link runs");
    let running = beside.ops.live.running();
    for write in WRITES {
        let said = beside.start(write, &[&free], &d.join("free-links"));
        assert!(said.to_lowercase().contains("an operation is already running"), "{write}: {said}");
        assert_eq!(beside.ops.live.running(), running, "{write} took the slot");
    }
    let mut out = Vec::new();
    start_transfer(&mut out, &mut beside.ops, "copy", vec![s(&free)], &s(&d.dir("else")), Ask::default());
    assert!(String::from_utf8_lossy(&out).contains("already running"), "a second transfer");
    release.send(()).unwrap();
    assert!(beside.finish(None).contains(r#""t":"linked","ok":1"#));
    assert_eq!(beside.start("duplicate", &[&free], &links), "");
    assert!(beside.finish(None).contains("free copy.txt"), "the slot is free again");
}

#[test]
fn undo_waits_for_the_job_and_then_takes_everything_back_in_order() {
    let d = TestDir::new("opscope-writes-undo");
    let _trash = TrashRoot::set(d.dir("trash"));
    let (source, dst, links) = (file(&d, "src/b.txt"), d.dir("dst"), d.dir("links"));
    let (item, gone) = (file(&d, "other/a.txt"), file(&d, "other/gone.txt"));
    let before = item.metadata().unwrap().permissions().mode();
    let mut beside = Beside::copy(&source, &dst);
    for write in ["duplicate", "link", "permissions", "trash"] {
        let said = if write == "trash" { beside.trash(&gone) } else { beside.start(write, &[&item], &links) + &beside.finish(None) };
        assert!(!said.contains(r#""t":"error""#), "{write}: {said}");
        let entries = beside.ops.journal.len();
        assert!(beside.undo().contains("already running") && beside.redo().contains("already running"), "after {write}");
        assert_eq!(beside.ops.journal.len(), entries);
    }
    let (made, link, landed) = (d.join("other/a copy.txt"), links.join("a.txt"), dst.join("b.txt"));
    beside.land_copy(&source, &landed);
    let mode = || item.metadata().unwrap().permissions().mode();
    let state = || (landed.exists(), gone.exists(), mode() == before, link.is_symlink(), made.exists());
    assert_eq!(state(), (true, false, false, true, true));
    for (op, after) in [
        ("copy", (false, false, false, true, true)),
        ("trash", (false, true, false, true, true)),
        ("permissions", (false, true, true, true, true)),
        ("link", (false, true, true, false, true)),
        ("duplicate", (false, true, true, false, false)),
    ] {
        let said = beside.undo();
        assert!(said.contains(&format!(r#""op":"{op}""#)), "{op}: {said}");
        assert_eq!(state(), after, "after undoing the {op}");
    }
    for (path, text) in [(&source, "src/b.txt"), (&item, "other/a.txt"), (&gone, "other/gone.txt")] {
        assert_eq!(std::fs::read_to_string(path).unwrap(), text);
    }
}
