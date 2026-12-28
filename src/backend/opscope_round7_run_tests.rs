use super::round7_tests::{action, admits, live, merge, rclone, send, submit, waiting, Server};
use super::tests::{archive_work, copy_work, s};
use super::*;
use crate::backend::jobwork::Work;
use crate::backend::opsdispatch;
use crate::backend::opsreq::{destdir::test_hook::after_check, OpMsg};
use std::os::unix::fs::symlink;
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

const SOON: Duration = Duration::from_secs(10);

pub(super) fn last(answers: &Receiver<OpMsg>) -> OpMsg {
    loop {
        match answers.recv_timeout(SOON).expect("the job never finished") {
            done @ (OpMsg::TransferDone { .. } | OpMsg::MergeDone { .. } | OpMsg::JobDone { .. }
                | OpMsg::Trashed { .. } | OpMsg::Duplicated { .. }) => return done,
            OpMsg::Item { ok: false, err, .. } => println!("an item failed: {err}"),
            _ => continue,
        }
    }
}

// Runs a queued job to its end; what is swapped is swapped once the job has its folders.
fn run(server: &Server, work: Work, swap: bool) -> OpMsg {
    let (tx, answers) = channel();
    let mut ops = Ops::new(tx);
    if swap {
        server.swap_once_taken();
    }
    submit(&mut ops, work);
    assert!(server.admits_beside(&mut ops), "an unrelated write beside the job");
    ops.jobs.rows[0].prepared = true;
    let (flags, tx) = (ops.detached.clone(), ops.tx.clone());
    ops.jobs.advance(&mut Vec::new(), &flags, &tx);
    last(&answers)
}

#[test]
fn r7_a_merge_stays_with_the_folders_it_was_proven_on() {
    for into in [false, true] {
        let server = Server::nfs();
        let (deep, from, dst) = (server.share.join("deep"), server.d.join("from"), server.d.join("dst"));
        let before = server.local();
        let work = if into { merge(from.join("folder"), deep) } else { merge(deep.join("folder"), dst.clone()) };
        let done = run(&server, work, true);
        let OpMsg::MergeDone { ok, failed, note, refused, .. } = done else { panic!("into: {into}: a merge line") };
        assert_eq!((ok, failed), (1, 0), "into: {into}: {note} {refused:?}");
        assert_eq!(server.local(), before, "into: {into}: the merge followed the new link");
        let landed = if into { server.share.join("saved/folder") } else { dst.join("folder") };
        let texts: Vec<_> = std::fs::read_dir(landed).unwrap().flatten().filter_map(|entry| std::fs::read_to_string(entry.path()).ok()).collect();
        assert!(texts.contains(&if into { "new" } else { "server" }.to_string()), "into: {into}: {texts:?}");
    }
}

#[test]
fn r7_jobs_that_work_by_name_stop_when_their_folder_changed() {
    type Make = fn(&Path, &Path, &Path) -> Work;
    let kinds: [(&str, Make); 6] = [
        ("compress from", |deep, _, dst| archive_work(true, vec![s(&deep.join("item"))], PathBuf::new(), dst.join("p.zip"))),
        ("compress into", |deep, from, _| archive_work(true, vec![s(&from.join("item"))], PathBuf::new(), deep.join("p.zip"))),
        ("extract from", |deep, _, dst| archive_work(false, vec![], deep.join("a.zip"), dst.join("a"))),
        ("send", |deep, _, _| send(&deep.join("item"))),
        ("rclone send", |deep, _, _| rclone(&deep.join("item"))),
        ("action", |deep, _, _| action(&[deep.join("item")])),
    ];
    for (name, make) in kinds {
        let server = Server::nfs();
        let work = make(&server.share.join("deep"), &server.d.join("from"), &server.d.join("dst"));
        let before = server.local();
        let OpMsg::JobDone { error, line, .. } = run(&server, work, true) else { panic!("{name}: a done line") };
        assert!(format!("{error}{line}").contains("a folder on the server changed"), "{name}: {error} {line}");
        assert_eq!(server.local(), before, "{name}: the job wrote through the new link");
        assert!(!server.d.join("dst/p.zip").exists() && !server.d.join("dst/a").exists(), "{name}: something was made");
        assert!(server.share.join("saved/item").exists(), "{name}");
    }
}

#[test]
fn r7_a_trash_stops_when_its_folder_changed() {
    let server = Server::nfs();
    let item = server.share.join("deep/item");
    assert!(server.admits_beside(&mut live(trash_scope(std::slice::from_ref(&item)))), "an unrelated write beside the trash");
    let before = server.local();
    let (tx, answers) = channel();
    let mut ops = Ops::new(tx);
    server.swap_once_taken();
    opsdispatch::start_trash(&mut Vec::new(), &mut ops, vec![s(&item)], 0, 0);
    let OpMsg::Trashed { ok, reason, .. } = last(&answers) else { panic!("a trashed line") };
    assert_eq!((ok, reason.contains("a folder on the server changed")), (0, true), "{reason}");
    assert_eq!(server.local(), before, "the trash followed the new link");
    assert!(server.share.join("saved/item").exists());
}

#[test]
fn r7_a_duplicate_stays_in_the_folder_it_was_proven_on() {
    let server = Server::nfs();
    let item = server.share.join("deep/item");
    assert!(server.admits_beside(&mut live(duplicate_scope(std::slice::from_ref(&item), &s(&item)))), "an unrelated write beside the duplicate");
    let before = server.local();
    let (tx, answers) = channel();
    let mut ops = Ops::new(tx);
    server.swap_once_taken();
    opsdispatch::start_duplicate(&mut Vec::new(), &mut ops, &s(&item), 0);
    let OpMsg::Duplicated { ok, path, err, entry } = last(&answers) else { panic!("a duplicated line") };
    assert!(ok, "{err}");
    assert_eq!(server.local(), before, "the duplicate followed the new link");
    let made = PathBuf::from(path);
    assert_eq!(made.parent(), Some(server.share.join("deep").as_path()), "the answer names the folder as the asker does");
    let saved = server.share.join("saved").join(made.file_name().unwrap());
    assert_eq!(std::fs::read_to_string(saved).unwrap(), "server");
    assert!(!format!("{:?}", entry.steps).contains("/proc/"));
}

// The literal source spelling reaches the worker as the request sent it.
fn move_named(server: &Server, source: String) -> Work {
    let mut work = copy_work(vec![], server.share.join("out"), true);
    if let Work::Transfer { paths, .. } = &mut work {
        paths.push(source);
    }
    server.d.dir("disk/out");
    work
}

#[test]
fn r7_a_file_spelled_as_a_folder_is_never_moved() {
    for ending in ["/", "/.", "/./", "//"] {
        let server = Server::nfs();
        let report = server.share.join("deep/item");
        let (tx, answers) = channel();
        let mut ops = Ops::new(tx);
        submit(&mut ops, move_named(&server, format!("{}{ending}", report.display())));
        let beside = server.admits_beside(&mut ops);
        ops.jobs.rows[0].prepared = true;
        let (flags, tx) = (ops.detached.clone(), ops.tx.clone());
        ops.jobs.advance(&mut Vec::new(), &flags, &tx);
        let OpMsg::TransferDone { ok, failed, .. } = last(&answers) else { panic!("a done line") };
        assert_eq!(std::fs::read_to_string(&report).ok().as_deref(), Some("server"), "{ending}: the file was moved");
        assert!(!server.share.join("out/item").exists(), "{ending}: the file landed");
        assert_eq!((ok, failed), (0, 1), "{ending}");
        assert!(!beside, "{ending}: a source nobody could open as a folder was trusted");
    }
    let server = Server::nfs();
    let report = server.share.join("deep/item");
    let done = run(&server, move_named(&server, s(&report)), false);
    assert!(matches!(done, OpMsg::TransferDone { ok: 1, failed: 0, .. }), "its plain name still moves");
    assert_eq!(std::fs::read_to_string(server.share.join("out/item")).unwrap(), "server");
    assert!(!report.exists());
}

#[test]
fn r7_a_folder_link_at_the_mount_root_is_never_followed_unproven() {
    for ending in ["/", "/."] {
        let server = Server::nfs();
        let folder = format!("{}{ending}", server.share.join("deep/folder").display());
        let link = format!("{}{ending}", server.share.join("link").display());
        let mut ops = waiting(move_named(&server, link));
        assert!(!admits(&mut ops, &server.d.join("local/a/folder")), "{ending}: a write where the source leads");
        let work = move_named(&server, folder);
        assert!(matches!(run(&server, work, false), OpMsg::TransferDone { ok: 1, failed: 0, .. }), "{ending}: a real folder moves");
        assert_eq!(std::fs::read_to_string(server.share.join("out/folder/x")).unwrap(), "server");
        assert!(!server.share.join("deep/folder").exists());
    }
}

#[test]
fn r7_a_folder_swapped_for_a_link_after_its_proof_moves_nothing() {
    for (source, ending) in [("deep/folder", "/"), ("folder", "/."), ("folder", "/")] {
        let server = Server::nfs();
        server.d.dir("disk/folder");
        let before = server.local();
        let (tx, answers) = channel();
        let mut ops = Ops::new(tx);
        submit(&mut ops, move_named(&server, format!("{}{ending}", server.share.join(source).display())));
        assert!(server.admits_beside(&mut ops), "{source}{ending}: a proven folder");
        std::fs::rename(server.share.join(source), server.share.join("kept")).unwrap();
        symlink(server.d.join("local/a/folder"), server.share.join(source)).unwrap();
        ops.jobs.rows[0].prepared = true;
        let (flags, tx) = (ops.detached.clone(), ops.tx.clone());
        ops.jobs.advance(&mut Vec::new(), &flags, &tx);
        let OpMsg::TransferDone { ok, failed, .. } = last(&answers) else { panic!("a done line") };
        assert_eq!(server.local(), before, "{source}{ending}: the move followed the new link");
        assert!(!server.share.join("out/folder").exists(), "{source}{ending}: the new link was moved");
        assert_eq!((ok, failed), (0, 1), "{source}{ending}");
        assert!(ops.jobs.rows[0].proof.has_pin(&server.share.join(source)), "{source}{ending}: held for itself");
    }
}

#[test]
fn r7_an_action_stops_when_its_item_became_a_link() {
    let server = Server::nfs();
    let plain = server.d.file("disk/plain", "server");
    let mut ops = waiting(action(&[plain.clone(), server.share.join("link")]));
    assert!(!server.admits_beside(&mut ops), "a link that was never read");
    let item = server.share.join("deep/item");
    let (tx, answers) = channel();
    let mut ops = Ops::new(tx);
    let target = server.d.join("local/a");
    after_check(&server.share.join("deep"), 1, move || {
        std::fs::remove_file(&plain).unwrap();
        symlink(target, plain).unwrap();
    });
    submit(&mut ops, action(&[server.share.join("plain"), item]));
    let OpMsg::JobDone { error, .. } = last(&answers) else { panic!("a done line") };
    assert!(error.contains("a folder on the server changed"), "{error}");
}
