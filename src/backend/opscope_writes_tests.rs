use super::tests::{copy_work, push_job, s};
use super::*;
use crate::backend::collide::Ask;
use crate::backend::jobwork::Work;
use crate::backend::opsdispatch::{do_permissions_batch, report_op, request_menu_action, start_duplicate, start_link, start_trash};
use crate::backend::opsreq::OpMsg;
use crate::backend::testdir::TestDir;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::slice::from_ref;
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

// The folders of a named file come with it.
fn file(d: &TestDir, name: &str) -> PathBuf {
    std::fs::create_dir_all(d.join(name).parent().unwrap()).unwrap();
    d.file(name, "x")
}

const WRITES: [&str; 5] = ["trash", "delete", "duplicate", "link", "permissions"];

struct TrashRoot;

impl TrashRoot {
    fn set(root: PathBuf) -> Self {
        crate::backend::hometrash::set_test_trash_root(Some(root));
        Self
    }
}

impl Drop for TrashRoot {
    fn drop(&mut self) {
        crate::backend::hometrash::set_test_trash_root(None);
    }
}

fn running(work: Option<Work>) -> (Ops, Receiver<OpMsg>) {
    let (tx, rx) = channel();
    let mut ops = Ops::new(tx);
    push_job(&mut ops, 1, "copy", State::Running, work);
    (ops, rx)
}

fn start(write: &str, ops: &mut Ops, item: &Path, dest: &Path) -> String {
    let (mut out, named) = (Vec::new(), vec![s(item)]);
    match write {
        "trash" => start_trash(&mut out, ops, named, 0, 0),
        "delete" => request_menu_action(&mut out, ops, r#"{"op":"delete","id":6,"token":1}"#.into(), named, None),
        "duplicate" => start_duplicate(&mut out, ops, &s(item), 0),
        "link" => start_link(&mut out, ops, "relative", named, &s(dest), Ask::default()),
        _ => do_permissions_batch(&mut out, ops, named, vec!["600".into()], 1),
    }
    String::from_utf8(out).unwrap()
}

fn refused(text: &str) -> bool {
    text.contains("already running")
}

#[test]
fn every_write_lands_beside_a_job_it_cannot_touch() {
    let d = TestDir::new("opscope-writes-beside");
    let _trash = TrashRoot::set(d.dir("trash"));
    let (src, dst, links) = (file(&d, "src/a.txt"), d.dir("dst"), d.dir("links"));
    for write in WRITES {
        let item = file(&d, &format!("other/{write}.txt"));
        let (mut ops, rx) = running(Some(copy_work(vec![src.clone()], dst.clone(), true)));
        let text = start(write, &mut ops, &item, &links);
        assert!(!refused(&text), "{write}: {text}");
        if write != "permissions" {
            let mut late = Vec::new();
            while ops.live.running().is_some() {
                report_op(&mut late, &mut ops, rx.recv_timeout(Duration::from_secs(10)).expect(write));
            }
        }
        assert_eq!(ops.jobs.unfinished(), 1, "{write} leaves the job alone");
    }
    assert!(d.join("other/duplicate copy.txt").exists());
    assert!(links.join("link.txt").symlink_metadata().unwrap().is_symlink());
    assert_eq!(d.join("other/permissions.txt").metadata().unwrap().permissions().mode() & 0o777, 0o600);
}

#[test]
fn every_write_refuses_what_a_job_reads_or_fills() {
    let d = TestDir::new("opscope-writes-owned");
    let _trash = TrashRoot::set(d.dir("trash"));
    let (tree, inner, dst, links) = (d.join("top/tree"), file(&d, "top/tree/in.txt"), d.join("to/dst"), d.dir("links"));
    let landed = file(&d, "to/dst/landed.txt");
    let hard = file(&d, "other/hard.txt");
    std::fs::hard_link(&hard, d.join("other/hard2.txt")).unwrap();
    symlink(d.join("top"), d.join("via")).unwrap();
    let owned = [tree.clone(), inner, d.join("top"), dst.clone(), landed, d.join("to"), d.join("via/tree"), d.join("via/tree/in.txt"), hard];
    for state in [State::Running, State::Waiting] {
        for item in &owned {
            for write in WRITES {
                let (mut ops, _rx) = running(Some(copy_work(vec![tree.clone()], dst.clone(), true)));
                ops.jobs.rows[0].state = state;
                let text = start(write, &mut ops, item, &links);
                assert!(refused(&text), "{write} {}: {text}", item.display());
                assert!(ops.live.running().is_none(), "a refused {write} takes no slot");
            }
        }
    }
    let free = file(&d, "free/f.txt");
    for write in WRITES {
        let (mut unknown, _rx) = running(None);
        assert!(refused(&start(write, &mut unknown, &free, &links)), "{write} beside a job of unknown files");
        let (mut busy, _rx) = running(Some(copy_work(vec![tree.clone()], dst.clone(), true)));
        busy.claim_transfer();
        assert!(refused(&start(write, &mut busy, &free, &links)), "{write} beside another write in the slot");
    }
    assert!(owned.iter().all(|item| item.exists()));
}

#[test]
fn a_link_folder_and_a_copy_name_are_part_of_the_write() {
    let d = TestDir::new("opscope-writes-names");
    let trash = d.dir("trash");
    let _root = TrashRoot::set(trash.clone());
    let (item, src, dst) = (file(&d, "other/a.txt"), file(&d, "src/in/b.txt"), d.dir("dst"));
    let (below, plain) = (d.dir("dst/below"), d.dir("plain"));
    symlink(&dst, d.join("to_dst")).unwrap();
    let (ops, _rx) = running(Some(copy_work(vec![src], dst.clone(), false)));
    let ask = Ask::default();
    for dest in [&dst, &below, &d.join("to_dst")] {
        assert!(blocks_link(&ops, from_ref(&item), dest, &ask), "{}", dest.display());
    }
    // A folder above or beside the job's files gets only the link's own names.
    for dest in [d.path(), &plain, &d.join("src/in")] {
        assert!(!blocks_link(&ops, from_ref(&item), dest, &ask), "{}", dest.display());
    }
    for named in ["same/b.txt", "same/B copy.txt", "same/dst"] {
        let same = file(&d, named);
        let into = if named.ends_with("dst") { d.path().to_path_buf() } else { d.join("src/in") };
        assert_eq!(blocks_link(&ops, from_ref(&same), &into, &ask), named != "same/B copy.txt", "{named}");
    }
    let fat = Ask::parse(r#"{"fat":"rename"}"#);
    assert!(blocks_link(&ops, from_ref(&item), d.path(), &fat));
    // The job fills a folder whose name the duplicate may take, and it only shares the start of the name.
    for (folder, blocked) in [("other/A copy.txt", true), ("other/b", false)] {
        let (ops, _rx) = running(Some(copy_work(vec![dst.clone()], d.dir(folder), false)));
        assert_eq!(blocks_duplicate(&ops, &s(&item), from_ref(&item)), blocked, "{folder}");
        assert!(!blocks_items(&ops, from_ref(&item)));
    }
    // A Replace moves the old item to Trash, so it also waits for a job that works in the Trash.
    let (ops, _rx) = running(Some(copy_work(vec![trash.join("files/x")], dst.clone(), false)));
    let replace = Ask::parse(r#"{"collide":"replace","collideId":7}"#);
    let merge = Ask::parse(r#"{"collide":"merge","collideId":7,"inner":"replace"}"#);
    d.dir("trash/files");
    assert!(blocks_link(&ops, from_ref(&item), &plain, &replace) && blocks_link(&ops, from_ref(&item), &plain, &merge));
    assert!(!blocks_link(&ops, from_ref(&item), &plain, &ask));
    assert!(blocks_trash(&ops, from_ref(&item)) && !blocks_items(&ops, from_ref(&item)));
}
