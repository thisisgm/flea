// What may change between the gate's answer and the write itself, and in which order a write and a job reach the journal.
use super::round2_tests::at_handoff;
use super::round7_tests::Server;
use super::tests::s;
use super::writes_mounts_tests::{mode, tree};
use super::writes_tests::{file, Beside, TrashRoot, SOON, WRITES};
use super::*;
use crate::backend::menu_actions::MenuActions;
use crate::backend::opsdispatch::test_hold_link;
use crate::backend::permissions::{apply_many, work::apply_batch_with};
use crate::backend::testdir::TestDir;
use std::os::unix::fs::symlink;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::channel;

const CHANGED: &str = "changed while another job runs";

// Gives each folder the other one's name.
fn exchange(one: &Path, other: &Path) {
    let aside = one.with_extension("aside");
    std::fs::rename(one, &aside).unwrap();
    std::fs::rename(other, one).unwrap();
    std::fs::rename(aside, other).unwrap();
}

// Puts a link to `to` where the folder or file was.
fn replace(at: &Path, to: &Path) {
    std::fs::rename(at, at.with_extension("saved")).unwrap();
    symlink(to, at).unwrap();
}

// A batch whose worker runs `before` after its last check of the names and right before it changes a mode.
fn permissions(beside: &mut Beside, item: &Path, before: impl FnOnce() + Send + 'static) -> String {
    let mut out = Vec::new();
    apply_batch_with(&mut out, &mut beside.ops, vec![s(item)], vec!["600".into()], 1, SOON, move |items| {
        before();
        apply_many(&items)
    });
    String::from_utf8(out).unwrap()
}

#[test]
fn an_item_spelled_as_a_folder_waits_for_the_job() {
    for write in WRITES.into_iter().rev() {
        for spelled in ["disk/link/", "disk/link/.", "disk/deep/", "from/folder/", "from/folder/."] {
            let server = Server::nfs();
            let (job, item) = (server.d.join("local/a"), server.d.join(spelled));
            let before = (mode(&job), server.local());
            let mut beside = Beside::copy(&job, &server.d.join("dst"));
            let said = beside.start(write, &[&item], &server.d.join("local/b")) + &beside.finish(None);
            assert_eq!((mode(&job), server.local()), before, "{write} {spelled} reached the job: {said}");
            assert!(said.contains("already running"), "{write} {spelled}: {said}");
        }
    }
}

#[test]
fn a_worker_needs_the_folder_an_item_is_spelled_as() {
    let server = Server::nfs();
    for (spelled, stands) in [("link/", false), ("link/.", false), ("deep/", true)] {
        let proof = Stand::over(Some(Stand::default()), &[server.share.join(spelled)]);
        drop(proof.view(&AtomicBool::new(false)));
        assert_eq!(proof.stands().is_ok(), stands, "{spelled}");
        proof.close();
    }
}

#[test]
fn an_item_exchanged_with_the_jobs_folder_stops_the_write() {
    for write in ["trash", "permissions", "duplicate", "link"] {
        let d = TestDir::new("opscope-writes-exchange");
        let _trash = TrashRoot::set(d.dir("trash"));
        let (pick, job, links) = (d.dir("free/pick"), d.dir("work/tree"), d.dir("links"));
        file(&d, "work/tree/in.txt");
        let before = (tree(&job), tree(&pick), mode(&job));
        let mut beside = Beside::copy(&job, &d.dir("dst"));
        let (one, other) = (pick.clone(), job.clone());
        at_handoff(move || exchange(&one, &other));
        let said = beside.start(write, &[&pick], &links) + &beside.finish(None);
        assert!(said.contains(CHANGED), "{write}: {said}");
        exchange(&pick, &job);
        assert_eq!((tree(&job), tree(&pick), mode(&job)), before, "{write} used the job's folder");
        assert!(tree(&links).is_empty() && tree(&d.join("free")).len() == 1, "{write} made something");
        assert!(beside.ops.journal.is_empty());
    }
}

#[test]
fn a_hard_link_to_the_jobs_file_keeps_its_mode() {
    // At the handoff the worker's look at the names finds it, later only the opened file can.
    for late in [false, true] {
        let d = TestDir::new("opscope-writes-relinked");
        let (job, item) = (file(&d, "src/x"), file(&d, "other/y"));
        let before = mode(&job);
        let mut beside = Beside::copy(&job, &d.dir("dst"));
        let (from, at) = (job.clone(), item.clone());
        let swap = move || {
            std::fs::rename(&at, at.with_extension("saved")).unwrap();
            std::fs::hard_link(from, at).unwrap();
        };
        let said = if late {
            permissions(&mut beside, &item, swap)
        } else {
            at_handoff(swap);
            beside.start("permissions", &[&item], &item)
        };
        assert_eq!(mode(&job), before, "late {late}: {said}");
        assert!(said.contains(if late { "the item was replaced" } else { CHANGED }), "late {late}: {said}");
        assert!(beside.ops.journal.is_empty());
    }
}

#[test]
fn a_mode_changes_only_on_the_item_that_was_compared() {
    let d = TestDir::new("opscope-writes-late");
    let (pick, job) = (d.dir("free/pick"), d.dir("work/tree"));
    let (item, before) = (file(&d, "other/y"), mode(&job));
    let mut beside = Beside::copy(&job, &d.dir("dst"));
    let (one, other) = (pick.clone(), job.clone());
    let said = permissions(&mut beside, &pick, move || exchange(&one, &other));
    assert!(said.contains("the item was replaced"), "{said}");
    assert_eq!((mode(&pick), mode(&job)), (before, before));
    // The job's folder gets a second name of the item itself.
    let (from, to) = (item.clone(), pick.join("z"));
    let said = permissions(&mut beside, &item, move || std::fs::hard_link(from, to).unwrap());
    assert!(said.contains("the item was replaced"), "{said}");
    assert!(mode(&item) != 0o600 && beside.ops.journal.is_empty());

    let server = Server::nfs();
    let (deep, local) = (server.share.join("deep"), server.d.join("local/a"));
    let before = mode(&local.join("item"));
    let mut beside = Beside::copy(&local, &server.d.join("dst"));
    let (at, to) = (deep.clone(), local.clone());
    let said = permissions(&mut beside, &deep.join("item"), move || replace(&at, &to)) + &beside.finish(None);
    assert!(said.contains("the item was replaced"), "{said}");
    assert_eq!(mode(&local.join("item")), before);
}

#[test]
fn a_link_lands_only_in_the_folder_that_was_compared() {
    for folder in ["local/b", "disk/deep", "disk"] {
        let server = Server::nfs();
        let (item, into, dst) = (server.d.join("local/a/item"), server.d.join(folder), server.d.join("dst"));
        let (job, before) = (tree(&dst), tree(&into));
        let mut beside = Beside::copy(&server.d.join("from/folder"), &dst);
        let (release, started) = test_hold_link(&into);
        assert_eq!(beside.start("link", &[&item], &into), "");
        started.recv_timeout(SOON).expect("the link's worker looked at its folders");
        replace(&into, &dst);
        release.send(()).unwrap();
        let said = beside.finish(None);
        assert_eq!(tree(&dst), job, "{folder}: the link landed in the job's folder: {said}");
        assert!(said.contains(r#""t":"error""#), "{folder}: {said}");
        std::fs::remove_file(&into).unwrap();
        std::fs::rename(into.with_extension("saved"), &into).unwrap();
        assert_eq!(tree(&into), before, "{folder}: {said}");
    }
    // A folder named through a link takes the link and names it as it was asked.
    let d = TestDir::new("opscope-writes-link-via");
    let (item, links, via) = (file(&d, "other/a.txt"), d.dir("links"), d.join("via"));
    symlink(&links, &via).unwrap();
    let mut beside = Beside::copy(&file(&d, "src/b.txt"), &d.dir("dst"));
    let said = beside.start("link", &[&item], &via) + &beside.finish(None);
    assert!(said.contains(r#""t":"linked","ok":1"#), "{said}");
    assert_eq!(std::fs::read_to_string(links.join("a.txt")).unwrap(), "other/a.txt");
    beside.ops.jobs.rows.clear();
    assert!(beside.undo().contains(r#""op":"link","ok":true"#));
    assert!(tree(&links).is_empty());
}

#[test]
fn permissions_on_a_server_and_a_copy_are_undone_last_finished_first() {
    for copy_first in [true, false] {
        let server = Server::nfs();
        let (item, source, landed) = (server.share.join("deep/item"), server.d.join("from/item"), server.d.join("dst/item"));
        let before = mode(&item);
        let mut beside = Beside::copy(&source, &server.d.join("dst"));
        let (release, held) = channel::<()>();
        assert_eq!(permissions(&mut beside, &item, move || held.recv_timeout(SOON).unwrap()), "");
        if copy_first {
            beside.land_copy(&source, &landed);
            assert!(beside.undo().contains("already running"), "Undo waits for the permissions");
        }
        release.send(()).unwrap();
        assert!(beside.finish(None).contains(r#""ok":true"#));
        if !copy_first {
            beside.land_copy(&source, &landed);
        }
        let state = || (landed.exists(), mode(&item) == before);
        assert_eq!(state(), (true, false));
        let steps = [("permissions", (true, true)), ("copy", (false, false))];
        let (op, after) = steps[usize::from(!copy_first)];
        let said = beside.undo();
        assert!(said.contains(&format!(r#""op":"{op}""#)), "copy first {copy_first}: {said}");
        assert_eq!(state(), after, "copy first {copy_first}");
        beside.undo();
        assert_eq!(state(), (false, true), "copy first {copy_first}");
    }
}

#[test]
fn a_delete_without_its_token_lets_the_server_folders_go() {
    let server = Server::nfs();
    let (tx, rx) = channel();
    let menu = MenuActions::new(tx);
    let proof = Stand::over(Some(Stand::default()), &[server.share.join("deep/item")]);
    assert_eq!(proof.wait_until_held(), 1);
    assert!(menu.start_delete(r#"{"c":"menuaction","op":"delete","id":6,"token":1}"#.into(), proof.clone()));
    assert!(rx.recv_timeout(SOON).is_ok());
    assert_eq!(proof.wait_until_held(), 0, "a refused delete keeps no folder open");
}
