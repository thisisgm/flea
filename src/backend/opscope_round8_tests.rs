use super::round2_tests::at_handoff;
use super::round7_run_tests::last;
use super::round7_tests::{action, live, submit, waiting, Server};
use super::tests::{copy_work, s};
use super::*;
use crate::backend::iomount::mount_table;
use crate::backend::jobwork::Work;
use crate::backend::menu_actions::{remote::test_seams::HoldGuard, Selected};
use crate::backend::opsdispatch::{created_request, start_duplicate, start_link_held};
use crate::backend::opsreq::destdir::{proved, test_hook::after_check, DEST_REPLACED};
use crate::backend::opsreq::{run_duplicate_requested, OpMsg, SourceReads};
use crate::backend::{actionrun, collide::Ask, renamework::test_request};
use std::cell::Cell;
use std::os::unix::fs::{symlink, MetadataExt};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MOVED_ON: &str = "a folder on the server changed";
const LOCAL_FOLDERS: usize = 1024;
// Well below the five seconds a server gets to answer one read.
const PROMPT: Duration = Duration::from_secs(3);

thread_local! {
    static RECHECKS: Cell<usize> = const { Cell::new(0) };
}

// One read of a server that a job makes right before it uses a name.
pub(super) fn recheck() {
    RECHECKS.with(|n| n.set(n.get() + 1));
}

// How often names below one folder were looked at, on any thread.
static SCANS: Mutex<Vec<(PathBuf, usize)>> = Mutex::new(Vec::new());

pub(super) fn probed(path: &Path) {
    let mut scans = SCANS.lock().unwrap();
    scans.iter_mut().filter(|(under, _)| path.starts_with(under)).for_each(|(_, seen)| *seen += 1);
}

// An action that runs its program once for each item.
fn each(run: &[&str], items: &[PathBuf]) -> Work {
    let mut work = action(items);
    if let Work::Action { action, .. } = &mut work {
        action.manifest.run = run.iter().map(|part| part.to_string()).collect();
    }
    work
}

// Runs a job of this kind on its own worker, to its last line.
fn finish(work: Work) -> OpMsg {
    let (tx, answers) = channel();
    let mut ops = Ops::new(tx);
    let starts_at_once = work.target().is_none();
    submit(&mut ops, work);
    if !starts_at_once {
        ops.jobs.rows[0].prepared = true;
        let (flags, tx) = (ops.detached.clone(), ops.tx.clone());
        ops.jobs.advance(&mut Vec::new(), &flags, &tx);
    }
    last(&answers)
}

// Runs an action on this thread, where its reads are counted.
fn act(work: Work, proof: Proof, cancel: Arc<AtomicBool>) -> (usize, String) {
    let Work::Action { action, paths, selection } = work else { panic!("an action") };
    let (tx, answers) = channel();
    proved::by_name(proof, cancel, |cancel| actionrun::background(1, &action, paths, selection, cancel, tx));
    let OpMsg::JobDone { failed, error, .. } = last(&answers) else { panic!("a done line") };
    (failed.len(), error)
}

fn open_below(root: &Path) -> usize {
    let fds = std::fs::read_dir("/proc/self/fd").unwrap();
    fds.flatten().filter(|fd| std::fs::read_link(fd.path()).is_ok_and(|at| at.starts_with(root))).count()
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|entry| s(Path::new(&entry.file_name()))).collect();
    names.sort();
    names
}

#[test]
fn r8_an_action_that_changes_its_files_runs_on_every_one() {
    let text = |at: PathBuf| std::fs::read_to_string(at).ok();
    for kind in ["nfs4 nas:/export", "fuse.sshfs box:/media", "fuseblk /dev/sdz1"] {
        for folder in ["deep", "."] {
            for program in ["mv", "sed", "rm"] {
                let server = Server::new("disk", kind);
                let at = if folder == "." { server.share.clone() } else { server.share.join(folder) };
                let items: Vec<PathBuf> = ["a", "b", "c"].iter().map(|name| at.join(name)).collect();
                items.iter().for_each(|item| std::fs::write(item, "server").unwrap());
                let run: &[&str] = match program {
                    "mv" => &["/usr/bin/mv", "--", "{path}", "{path}.done"],
                    "sed" => &["/usr/bin/sed", "-i", "s/server/edited/", "{path}"],
                    _ => &["/usr/bin/rm", "--", "{path}"],
                };
                let OpMsg::JobDone { failed, error, .. } = finish(each(run, &items)) else { panic!("a done line") };
                let on = format!("{program} in {folder} on {kind}");
                for item in &items {
                    let name = s(item);
                    match program {
                        "mv" => assert_eq!((item.exists(), text(format!("{name}.done").into()).as_deref()), (false, Some("server")), "{on}: {name}: {error}"),
                        "sed" => assert_eq!(text(item.clone()).as_deref(), Some("edited"), "{on}: {name}: {error}"),
                        _ => assert!(!item.exists(), "{on}: {name}: {error}"),
                    }
                }
                assert_eq!((failed.len(), error.as_str()), (0, ""), "{on}");
            }
        }
    }
}

#[test]
fn r8_an_action_refuses_only_the_item_that_became_a_link() {
    let server = Server::nfs();
    let deep = server.share.join("deep");
    let items: Vec<PathBuf> = ["a", "b", "c"].iter().map(|name| server.d.file(&format!("disk/deep/{name}"), "server")).collect();
    let (next, target, before) = (items[1].clone(), server.d.join("local/a/item"), server.local());
    // Swapped before the selection is read again, so only the job's own check of the item can tell.
    after_check(&deep, 1, move || {
        std::fs::remove_file(&next).unwrap();
        symlink(target, next).unwrap();
    });
    let run = ["/usr/bin/sh", "-c", "echo edited >> \"$1\"; mv -- \"$1\" \"$1.done\"", "sh", "{path}"];
    let OpMsg::JobDone { failed, error, .. } = finish(each(&run, &items)) else { panic!("a done line") };
    assert!(deep.join("a.done").exists() && deep.join("c.done").exists(), "an item nobody touched was left out: {error}");
    assert!(items[1].is_symlink() && !deep.join("b.done").exists(), "the program ran on the new link");
    assert_eq!(server.local(), before, "the program wrote through the new link");
    assert_eq!(failed.len(), 1, "{error}");
    assert!(error.contains(MOVED_ON), "{error}");
}

#[test]
fn r8_control_a_script_checks_every_item_it_is_given() {
    let server = Server::nfs();
    let items: Vec<PathBuf> = ["a", "b", "c"].iter().map(|name| server.d.file(&format!("disk/deep/{name}"), "server")).collect();
    let mut work = each(&["/usr/bin/rm"], &items);
    if let Work::Action { action, .. } = &mut work {
        action.script = true;
    }
    let (end, target) = (items[2].clone(), server.d.join("local/a/item"));
    after_check(&server.share.join("deep"), 1, move || {
        std::fs::remove_file(&end).unwrap();
        symlink(target, end).unwrap();
    });
    let OpMsg::JobDone { failed, error, .. } = finish(work) else { panic!("a done line") };
    assert!(items[0].exists() && items[1].exists() && items[2].is_symlink(), "the script ran: {error}");
    assert_eq!(failed.len(), 3);
    assert!(error.contains(MOVED_ON), "{error}");
}

#[test]
fn r8_an_actions_reads_grow_with_its_files_and_not_with_their_square() {
    for count in [200, 800] {
        let server = Server::nfs();
        let items: Vec<PathBuf> = (0..count).map(|i| server.d.file(&format!("disk/deep/f{i}"), "server")).collect();
        let (work, cancel) = (each(&["/usr/bin/true"], &items), Arc::new(AtomicBool::new(false)));
        let proof = Proof::of(&work, &cancel);
        assert_eq!(proof.wait_until_held(), 1);
        assert!(items.iter().all(|item| proof.is_plain(item)), "every item has a check to make");
        RECHECKS.with(|n| n.set(0));
        let started = Instant::now();
        assert_eq!(act(work, proof, cancel), (0, String::new()));
        let reads = RECHECKS.with(Cell::get);
        println!("{reads} reads on the server for {count} files, {:?}", started.elapsed());
        assert_eq!(reads, 2 * count, "{count} files: one read of the folder and one of the item for each");
    }
}

#[test]
fn r8_a_copy_never_follows_a_server_link_spelled_as_a_folder() {
    for ending in ["/", "/.", "/./", "//"] {
        for link in ["link", "deep/inner"] {
            for moving in [false, true] {
                let server = Server::nfs();
                symlink(server.d.join("local/a"), server.share.join("deep/inner")).unwrap();
                let (dst, before) = (server.d.join("dst"), server.local());
                let source = PathBuf::from(format!("{}{ending}", server.share.join(link).display()));
                let done = finish(copy_work(vec![source], dst.clone(), moving));
                let on = format!("{link}{ending}, moving: {moving}");
                assert_eq!(names(&dst), ["folder"], "{on}: what the link leads to landed");
                assert!(names(&dst.join("folder")).is_empty(), "{on}");
                assert!(matches!(done, OpMsg::TransferDone { ok: 0, failed: 1, .. }), "{on}: the copy was refused");
                assert_eq!(server.local(), before, "{on}");
                assert!(server.share.join(link).is_symlink(), "{on}");
            }
        }
    }
    let server = Server::nfs();
    let dst = server.d.join("dst");
    let done = finish(copy_work(vec![server.share.join("link")], dst.clone(), false));
    assert!(matches!(done, OpMsg::TransferDone { ok: 1, failed: 0, .. }), "the bare name still copies the link");
    assert_eq!(std::fs::read_link(dst.join("link")).unwrap(), server.d.join("local/a"));
    // A mount root and a local folder need no proof, so either may still be spelled as a folder.
    for (source, landed) in [("disk/", "disk/deep/item"), ("from/.", "from/item")] {
        let source = PathBuf::from(format!("{}/{source}", server.d.path().display()));
        let done = finish(copy_work(vec![source.clone()], dst.clone(), false));
        assert!(matches!(done, OpMsg::TransferDone { ok: 1, failed: 0, .. }), "{}", source.display());
        assert!(dst.join(landed).exists(), "{}", source.display());
    }
}

#[test]
fn r8_a_duplicate_never_follows_a_server_link_spelled_as_a_folder() {
    for ending in ["/", "/."] {
        let server = Server::nfs();
        let before = names(&server.share);
        let (tx, answers) = channel();
        let mut ops = Ops::new(tx);
        start_duplicate(&mut Vec::new(), &mut ops, &format!("{}{ending}", server.share.join("link").display()), 0);
        let OpMsg::Duplicated { ok, err, .. } = last(&answers) else { panic!("a duplicated line") };
        assert_eq!(names(&server.share), before, "{ending}: what the link leads to landed");
        assert!(!ok && err.contains(MOVED_ON), "{ending}: {err}");
    }
}

#[test]
fn r8_a_refused_duplicate_leaves_no_server_folder_open() {
    let server = Server::nfs();
    let item = server.share.join("deep/item");
    let ops = live(duplicate_scope(std::slice::from_ref(&item), &s(&item)));
    let proof = live_proof(&ops);
    assert_eq!((proof.wait_until_held(), open_below(&server.share)), (1, 1));
    let (tx, answers) = channel();
    let other = Selected::inspect(&s(&server.d.join("from/item"))).unwrap();
    run_duplicate_requested(s(&item), tx, Some(vec![other]), 0, proof);
    assert!(matches!(last(&answers), OpMsg::Duplicated { ok: false, .. }), "a selection that changed");
    assert_eq!(open_below(&server.share), 0, "the drive cannot be ejected");
}

#[test]
fn r8_a_refused_link_leaves_no_server_folder_open() {
    let server = Server::nfs();
    let (tx, answers) = channel();
    let mut ops = Ops::new(tx);
    let (deep, source) = (s(&server.share.join("deep")), s(&server.d.join("from/item")));
    // Another folder than the one that was shown.
    start_link_held(&mut Vec::new(), &mut ops, "symlink", vec![source], (&deep, Some((1, 1))), Ask::default(), None);
    let done = answers.recv_timeout(Duration::from_secs(10)).expect("the link ends");
    assert!(matches!(done, OpMsg::Linked { ok: 0, failed: 1, .. }), "a destination that changed");
    live_proof(&ops).wait_until_held();
    assert_eq!(open_below(&server.share), 0, "the drive cannot be ejected");
}

#[test]
fn r8_a_cancelled_look_reads_no_more_names() {
    let server = Server::nfs();
    let mut sources: Vec<PathBuf> = (1..LOCAL_FOLDERS).map(|i| server.d.dir(&format!("tree/f{i}")).join("item")).collect();
    sources.push(server.share.join("deep/item"));
    let tree = server.d.join("tree");
    for (cancelled, least) in [(false, LOCAL_FOLDERS - 1), (true, 0)] {
        SCANS.lock().unwrap().push((tree.clone(), 0));
        let work = copy_work(sources.clone(), server.d.join("dst"), false);
        Proof::of(&work, &Arc::new(AtomicBool::new(cancelled))).wait_until_held();
        let mut scans = SCANS.lock().unwrap();
        let at = scans.iter().position(|(under, _)| *under == tree).unwrap();
        let (_, seen) = scans.remove(at);
        drop(scans);
        println!("{seen} names read below the folder, cancelled: {cancelled}");
        assert!(if cancelled { seen == least } else { seen >= least }, "{seen} names read, cancelled: {cancelled}");
    }
}

#[test]
fn r8_cancel_ends_a_check_that_waits_for_a_silent_server() {
    let server = Server::nfs();
    let item = server.share.join("deep/item");
    let (work, cancel) = (each(&["/usr/bin/rm", "--", "{path}"], std::slice::from_ref(&item)), Arc::new(AtomicBool::new(false)));
    let proof = Proof::of(&work, &cancel);
    assert_eq!(proof.wait_until_held(), 1);
    // Both of the server's readers sit in a read that does not end.
    let table = mount_table().unwrap();
    let mut held = Vec::new();
    for name in ["one", "two"] {
        let file = server.d.file(&format!("disk/{name}"), "server");
        let shown = Selected::inspect(&s(&file)).unwrap();
        let (hold, _, entered, release) = HoldGuard::install(file.clone(), None);
        let (table, over) = (Arc::clone(&table), Arc::new(AtomicBool::new(false)));
        let stop = Arc::clone(&over);
        let reader = std::thread::spawn(move || {
            let _ = SourceReads::new(table).metadata(&file, Some(&shown), "transfer", Some(&|| stop.load(Ordering::Relaxed)));
        });
        entered.recv_timeout(PROMPT).expect("the reader never reached its file");
        held.push((hold, release, over, reader));
    }
    let press = Arc::clone(&cancel);
    let pressed = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        press.store(true, Ordering::Relaxed);
    });
    let started = Instant::now();
    let done = act(work, proof, cancel);
    let took = started.elapsed();
    pressed.join().unwrap();
    for (hold, release, over, reader) in held {
        over.store(true, Ordering::Relaxed);
        drop((hold, release));
        reader.join().unwrap();
    }
    println!("the cancelled check ended after {took:?}: {done:?}");
    assert!(item.exists(), "the program ran without its check");
    assert!(took < PROMPT, "Cancel waited {took:?} for a silent server");
}

// Asks for "made" in a folder the request names by its identity, and reads every line up to the last.
fn create(ops: &mut Ops, command: &str, parent: &Path, shown: (u64, u64)) -> String {
    let mut out = Vec::new();
    test_request(&mut out, ops, |out, ops| {
        let (parent, name, into) = (s(parent), "made".to_string(), Ok(Some(shown)));
        match command {
            "mkdir" => created_request::mkdir_into(out, ops, &parent, name, None, 7, into),
            _ => created_request::newfile_into(out, ops, &parent, name, 7, into),
        }
    });
    String::from_utf8(out).unwrap()
}

// A local copy from "from" into "dst" that has not ended, and the folder a request was shown.
fn beside_a_copy(folder: &str) -> (Server, Ops, PathBuf, (u64, u64)) {
    let server = Server::nfs();
    let ops = waiting(copy_work(vec![server.d.join("from/item")], server.d.join("dst"), false));
    ops.jobs.rows[0].proof.wait_until_held();
    let parent = server.d.join(folder);
    let meta = parent.metadata().unwrap();
    (server, ops, parent, (meta.dev(), meta.ino()))
}

#[test]
fn r9_a_creation_with_an_identity_writes_through_the_folder_the_gate_holds() {
    for command in ["mkdir", "newfile"] {
        for folder in ["disk/deep", "local/b"] {
            let (_server, mut ops, parent, shown) = beside_a_copy(folder);
            let looked = Arc::new(AtomicBool::new(false));
            let seen = Arc::clone(&looked);
            after_check(&parent, 1, move || seen.store(true, Ordering::Relaxed));
            let reply = create(&mut ops, command, &parent, shown);
            let on = format!("{command} in {folder}: {reply}");
            assert!(parent.join("made").exists() && reply.contains(&format!("\"path\":\"{}\"", s(&parent.join("made")))), "{on}");
            assert!(!looked.load(Ordering::Relaxed), "the held folder was looked up by name again: {on}");
            assert_eq!(open_below(&parent), 0, "{on}");
        }
        let (_server, mut ops, parent, shown) = beside_a_copy("dst");
        let reply = create(&mut ops, command, &parent, shown);
        assert!(reply.contains("operation is already running") && !parent.join("made").exists(), "{command}: {reply}");
    }
}

#[test]
fn r9_a_creation_refuses_a_folder_that_is_not_the_one_it_was_shown() {
    for command in ["mkdir", "newfile"] {
        for folder in ["disk/deep", "local/b"] {
            for (link, late) in [(false, false), (false, true), (true, false), (true, true)] {
                let (_server, mut ops, parent, shown) = beside_a_copy(folder);
                let (name, saved) = (parent.clone(), parent.with_file_name("saved"));
                let moved = saved.clone();
                let swap = move || {
                    std::fs::rename(&name, &moved).unwrap();
                    if link { symlink(moved, name).unwrap() } else { std::fs::create_dir(name).unwrap() }
                };
                if late { at_handoff(swap) } else { swap() }
                let reply = create(&mut ops, command, &parent, shown);
                let on = format!("{command} in {folder}, link: {link}, after the gate: {late}: {reply}");
                assert!(saved.exists() && reply.contains(DEST_REPLACED), "{on}");
                assert!(!parent.join("made").exists() && !saved.join("made").exists(), "{on}");
                assert_eq!((open_below(&parent), open_below(&saved)), (0, 0), "{on}");
            }
        }
    }
}
