// What may change between the gate's answer and the write itself, and in which order a write and a job reach the journal.
use super::round2_tests::at_handoff;
use super::round5_tests::{real_mount_id, server_body};
use super::round7_tests::Server;
use super::tests::s;
use super::writes_mounts_tests::{mode, tree};
use super::writes_tests::{file, Beside, TrashRoot, SOON, WRITES};
use super::*;
use crate::backend::collide::Ask;
use crate::backend::link::{place, LinkKind};
use crate::backend::menu_actions::MenuActions;
use crate::backend::opsdispatch::{start_link, test_hold_link};
use crate::backend::opsreq::destdir::proved;
use crate::backend::permissions::{apply_many, work::apply_batch_with};
use crate::backend::{iomount, testdir::TestDir};
use std::os::unix::fs::{symlink, MetadataExt};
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
    let beside = Beside::copy(&server.d.join("from/folder"), &server.d.join("dst"));
    for (spelled, stands) in [("link/", false), ("link/.", false), ("deep/", true)] {
        let stand = admit_items(&beside.ops, &[server.share.join("item")]).unwrap();
        let proof = Stand::over(stand, &[server.share.join(spelled)]);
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

// Paste as hard links without a held list, whose worker waits before its first source.
fn hard_link(beside: &mut Beside, source: &Path, into: &Path, before: impl FnOnce()) -> String {
    let (mut out, (release, started)) = (Vec::new(), test_hold_link(into));
    start_link(&mut out, &mut beside.ops, "hard", vec![s(source)], &s(into), Ask::default());
    assert!(out.is_empty(), "{}", String::from_utf8_lossy(&out));
    started.recv_timeout(SOON).expect("the link's worker looked at its sources");
    before();
    release.send(()).unwrap();
    beside.finish(None)
}

fn names(file: &Path) -> u64 {
    file.symlink_metadata().unwrap().nlink()
}

#[test]
fn a_mode_changes_only_on_the_mount_that_was_compared() {
    for (spelled, swap) in [("via/disk", true), ("via/disk", false), ("disk", false)] {
        let server = Server::nfs();
        let (job, via) = (server.d.dir("local/a/disk"), server.d.join("via"));
        symlink(server.d.path(), &via).unwrap();
        let (before, share) = (mode(&job), mode(&server.share));
        let mut beside = Beside::copy(&job, &server.d.join("dst"));
        let to = server.d.join("local/a");
        let retarget = move || {
            if swap {
                std::fs::remove_file(&via).unwrap();
                symlink(to, via).unwrap();
            }
        };
        let said = permissions(&mut beside, &server.d.join(spelled), retarget) + &beside.finish(None);
        assert_eq!(mode(&job), before, "{spelled}: {said}");
        assert_eq!(mode(&server.share), if swap { share } else { 0o600 }, "{spelled}: {said}");
        assert_eq!(said.contains("the item was replaced"), swap, "{spelled}: {said}");
        assert_eq!(beside.ops.journal.is_empty(), swap, "{spelled}: {said}");
        if !swap {
            beside.ops.jobs.rows.clear();
            beside.undo();
            assert_eq!(mode(&server.share), share, "{spelled} is undone");
        }
    }
}

#[test]
fn a_hard_link_is_made_only_of_the_source_that_was_compared() {
    for swap in [true, false] {
        let d = TestDir::new("opscope-writes-hard");
        let (free, job, via, links) = (file(&d, "free/x"), file(&d, "work/x"), d.join("via"), d.dir("links"));
        symlink(d.join("free"), &via).unwrap();
        let mut beside = Beside::copy(&job, &d.dir("dst"));
        let said = hard_link(&mut beside, &via.join("x"), &links, || {
            if swap {
                std::fs::remove_file(&via).unwrap();
                symlink(d.join("work"), &via).unwrap();
            }
        });
        assert_eq!(said.contains(r#""t":"error""#), swap, "{said}");
        assert_eq!((names(&job), names(&free)), (1, if swap { 1 } else { 2 }), "{said}");
        assert_eq!((links.join("x").exists(), beside.ops.journal.is_empty()), (!swap, swap), "{said}");
    }
    // The folder of a source on a server becomes a link to the job's folder.
    for swap in [true, false] {
        let server = Server::nfs();
        let (deep, local) = (server.share.join("deep"), server.d.join("local/a"));
        let into = if swap { server.d.join("local/b") } else { server.d.dir("disk/links") };
        let mut beside = Beside::copy(&local, &server.d.join("dst"));
        let said = hard_link(&mut beside, &deep.join("item"), &into, || if swap { replace(&deep, &local) });
        assert_eq!(names(&local.join("item")), 1, "{said}");
        assert_eq!((into.join("item").exists(), beside.ops.journal.is_empty()), (!swap, swap), "{said}");
    }
}

#[test]
fn a_staged_hard_link_is_compared_before_it_gets_its_name() {
    let d = TestDir::new("opscope-writes-staged");
    let (free, job, via, links) = (file(&d, "free/x"), file(&d, "work/x"), d.join("via"), d.dir("links"));
    let (source, meta) = (via.join("x"), free.metadata().unwrap());
    let land = || {
        let stand = Stand { items: [(source.clone(), Some((meta.dev(), meta.ino())))].into(), ..Stand::default() };
        let proof = Stand::over(Some(stand), std::slice::from_ref(&source));
        proved::by_name(proof, Default::default(), |_| place(&LinkKind::Hard, &source, &links.join("x"), None)).is_ok()
    };
    symlink(d.join("work"), &via).unwrap();
    assert!(!land(), "a link of the job's file");
    std::fs::remove_file(&via).unwrap();
    symlink(d.join("free"), &via).unwrap();
    let second = d.join("free/second");
    std::fs::hard_link(&free, &second).unwrap();
    assert!(!land(), "a source with a second name");
    assert!(tree(&links).is_empty());
    std::fs::remove_file(second).unwrap();
    assert!(land(), "the source that was compared");
    assert_eq!((names(&job), names(&free)), (1, 2));
}

#[test]
fn a_server_file_with_a_second_name_is_left_alone() {
    for folder in ["disk/deep", "disk"] {
        let server = Server::nfs();
        server.d.file("disk/item", "server");
        let at = server.d.join(folder);
        let (item, other, links) = (at.join("item"), at.join("other"), server.d.dir("disk/links"));
        std::fs::hard_link(&item, &other).unwrap();
        let before = mode(&item);
        let mut beside = Beside::copy(&server.d.join("from/folder"), &server.d.join("dst"));
        // The request loop asks the server nothing.
        let ask = |beside: &mut Beside| {
            walk::set_forbid_probe(Some(server.share.clone()));
            let said = permissions(beside, &item, || {});
            walk::set_forbid_probe(None);
            said + &beside.finish(None)
        };
        let said = ask(&mut beside);
        assert_eq!((mode(&item), mode(&other)), (before, before), "{folder}: {said}");
        assert!(said.contains("has a second name") && beside.ops.journal.is_empty(), "{folder}: {said}");
        let said = hard_link(&mut beside, &item, &links, || {});
        assert!(said.contains("has a second name") && names(&item) == 2, "{folder}: {said}");
        std::fs::remove_file(&other).unwrap();
        let said = ask(&mut beside);
        assert_eq!(mode(&item), 0o600, "{folder}: {said}");
    }
}

// The share's mount as the gate and then the proof read it: what its number is above the real one, and its server.
type Seen = [(u32, &'static str); 2];
const REPLACED: Seen = [(1, "nfs4 nas:/old"), (0, "nfs4 nas:/new")];
const REMOUNTED: Seen = [(1, "nfs4 nas:/old"), (0, "nfs4 nas:/old")];
const SAME_NUMBER: Seen = [(0, "nfs4 nas:/old"), (0, "nfs4 nas:/new")];
const AFTER_THE_PROOF: Seen = [(1, "nfs4 nas:/old"); 2];
const KEPT: Seen = [(0, "nfs4 nas:/old"); 2];

// Starts each write on the share, its own item and a deeper one, and checks that it stops, or lands where the mount stays.
fn on_mount(writes: &[&str], seen: Seen) {
    for (write, item) in writes.iter().flat_map(|write| ["disk", "disk/item", "disk/deep/item"].map(|item| (*write, item))) {
        let server = Server::nfs();
        server.d.file("disk/item", "server");
        let (at, id) = (server.d.join(item), real_mount_id(&server.share));
        let [was, now] = seen.map(|(more, kind)| server_body(&server.share, id + more, kind));
        // The server's own guard clears the table.
        std::mem::forget(iomount::test_hold_body(was));
        at_handoff(move || std::mem::forget(iomount::test_hold_body(now)));
        let before = tree(server.d.path());
        let mut beside = Beside::copy(&server.d.join("from/folder"), &server.d.join("dst"));
        // The request loop asks the server nothing.
        walk::set_forbid_probe(Some(server.share.clone()));
        let said = beside.start(write, &[&at], &server.d.join("local/b"));
        walk::set_forbid_probe(None);
        let said = said + &beside.finish(None);
        assert!(!said.contains("already running"), "{write} {item}: {said}");
        let stops = seen != KEPT;
        assert_eq!(said.contains("while another job runs"), stops, "{write} {item}: {said}");
        assert_eq!(beside.ops.journal.is_empty(), stops, "{write} {item}: {said}");
        if stops {
            assert_eq!(tree(server.d.path()), before, "{write} {item}: {said}");
        } else if write == "permissions" {
            assert_eq!(mode(&at), 0o600, "{item}: {said}");
        }
    }
}

#[test]
fn a_mode_stays_when_another_mount_took_the_checked_place() { on_mount(&["permissions"], REPLACED); }

#[test]
fn no_write_uses_a_mount_that_took_the_checked_place() { on_mount(&["trash", "duplicate", "link"], REPLACED); }

#[test]
fn the_same_server_mounted_anew_is_another_mount() { on_mount(&["permissions", "trash", "duplicate", "link"], REMOUNTED); }

#[test]
fn a_mount_with_the_number_of_the_checked_one_is_another() { on_mount(&["permissions", "trash", "duplicate", "link"], SAME_NUMBER); }

#[test]
fn a_mount_replaced_after_the_proof_stops_the_write() { on_mount(&["permissions", "trash", "duplicate", "link"], AFTER_THE_PROOF); }

#[test]
fn a_write_lands_while_the_checked_mount_stays() { on_mount(&["permissions", "duplicate", "link"], KEPT); }
