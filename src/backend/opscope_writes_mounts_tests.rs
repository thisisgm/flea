use super::round2_tests::{at_handoff, omarchy, EXT4};
use super::round7_tests::Server;
use super::tests::{copy_work, s};
use super::writes_tests::{file, Beside, TrashRoot, WRITES};
use super::*;
use crate::backend::collide::Ask;
use crate::backend::opsdispatch::{do_permissions_batch, start_duplicate, start_link, start_trash};
use crate::backend::{iomount, testdir::TestDir};
use std::os::unix::fs::{symlink, PermissionsExt};

const FOLDERS: usize = 1_000;

// Fails the test when a walk on the request loop reads below this folder.
struct Quiet;

impl Quiet {
    fn below(server: &Path) -> Self {
        walk::set_forbid_probe(Some(server.to_path_buf()));
        Self
    }
}

impl Drop for Quiet {
    fn drop(&mut self) {
        walk::set_forbid_probe(None);
    }
}

pub(super) fn mode(path: &Path) -> u32 {
    path.metadata().unwrap().permissions().mode() & 0o777
}

// Every name below a folder with what it holds, to show that nothing there changed.
pub(super) fn tree(root: &Path) -> Vec<(PathBuf, u32, String)> {
    let (mut left, mut found) = (vec![root.to_path_buf()], Vec::new());
    while let Some(dir) = left.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let at = entry.unwrap().path();
            if at.is_dir() { left.push(at.clone()); }
            found.push((at.clone(), mode(&at), std::fs::read_to_string(&at).unwrap_or_default()));
        }
    }
    found.sort();
    found
}

// Starts a write that the gate must let through, and answers all it said.
fn admitted(beside: &mut Beside, write: &str, item: &Path, dest: &Path) -> String {
    let said = beside.start(write, &[item], dest);
    assert!(!said.contains("already running"), "{write} {}: {said}", item.display());
    said + &beside.finish(None)
}

#[test]
fn a_disk_mounted_twice_refuses_only_what_reaches_the_job() {
    let d = TestDir::new("opscope-writes-btrfs");
    let _trash = TrashRoot::set(d.dir("trash"));
    let top = "run/omarchy-boot/top/@home/user";
    let (a, dst, links) = (d.dir("home/user/a"), d.dir("home/user/dst"), d.dir("home/user/links"));
    let job = file(&d, "home/user/a/in.txt");
    let reaches = [
        file(&d, &format!("{top}/a/in.txt")), d.join(&format!("{top}/a")), d.join(top), d.join("run"), d.join("run/omarchy-boot"),
        file(&d, &format!("{top}/dst/x.txt")), job,
    ];
    let _mounts = iomount::test_hold_body(omarchy(d.path()));
    for write in WRITES {
        for item in &reaches {
            println!("{write}: {}", item.display());
            Beside::copy(&a, &dst).refuses(write, item, &links);
        }
        // The job itself runs on the other view of the disk.
        let free = file(&d, &format!("home/user/b/{write}.txt"));
        Beside::copy(&d.join(&format!("{top}/b")), &dst).refuses(write, &free, &links);
        if write != "trash" {
            admitted(&mut Beside::copy(&a, &dst), write, &free, &links);
        }
    }
    Beside::copy(&a, &dst).refuses("link", &file(&d, "home/user/b/free.txt"), &d.join(&format!("{top}/dst")));
    let (free, mut beside) = (d.join("home/user/b/free.txt"), Beside::copy(&a, &dst));
    let gone = free.clone();
    at_handoff(move || std::fs::remove_file(gone).unwrap());
    assert!(beside.start("trash", &[&free], &links).contains("trashstarted"));
    beside.finish(None);
}

#[test]
fn a_bind_mount_and_an_opaque_view_refuse_what_they_may_show() {
    let d = TestDir::new("opscope-writes-bind");
    let _trash = TrashRoot::set(d.dir("trash"));
    let (a, dst, links) = (d.dir("a"), d.dir("dst"), d.dir("links"));
    let (twin, layer, auto) = (file(&d, "views/twin/x.txt"), file(&d, "layer/x.txt"), file(&d, "idle/auto/x.txt"));
    let free = file(&d, "free/x.txt");
    let body = format!(
        "{EXT4}2 1 8:1 {} {} rw - ext4 /dev/vda rw\n3 1 0:70 / {} rw - overlay overlay rw\n4 1 0:71 / {} rw - autofs systemd-1 rw\n",
        a.display(), d.join("views/twin").display(), d.join("layer").display(), d.join("idle/auto").display(),
    );
    let _mounts = iomount::test_hold_body(body);
    for write in WRITES {
        for item in [&twin, &d.join("views"), &layer, &auto, &d.join("idle")] {
            println!("{write}: {}", item.display());
            Beside::copy(&a, &dst).refuses(write, item, &links);
        }
        if write != "trash" {
            admitted(&mut Beside::copy(&a, &dst), write, &free, &links);
        }
    }
}

#[test]
fn an_unreadable_mount_table_refuses_every_write() {
    let d = TestDir::new("opscope-writes-table");
    let _trash = TrashRoot::set(d.dir("trash"));
    let (a, dst, free) = (d.dir("a"), d.dir("dst"), file(&d, "free/x.txt"));
    let _mounts = iomount::test_hold_body("not a mount table\n".into());
    for write in WRITES {
        Beside::copy(&a, &dst).refuses(write, &free, &d.join("free"));
    }
}

#[test]
fn a_server_is_judged_whole_and_never_read_on_the_loop() {
    for write in WRITES.into_iter().filter(|write| *write != "delete") {
        let server = Server::nfs();
        let (item, local) = (server.share.join("deep/item"), server.d.join("local/b"));
        let to_server = server.d.join("to-server");
        symlink(&server.share, &to_server).unwrap();
        let _quiet = Quiet::below(&server.share);
        let job = server.d.join("from/folder");
        Beside::copy(&server.share.join("folder"), &server.d.join("dst")).refuses(write, &item, &local);
        Beside::copy(&job, &server.share.join("into")).refuses(write, &item, &local);
        Beside::copy(&server.share.join("folder"), &server.d.join("dst")).refuses(write, &to_server, &local);
        // Only the worker can see that this folder is a link, so it does nothing there.
        let before = server.local();
        let behind = server.share.join("link");
        let said = admitted(&mut Beside::copy(&job, &server.d.join("dst")), write, &behind.join("item"), &behind);
        assert!(said.contains("could not be checked while another job runs"), "{write}: {said}");
        assert_eq!(server.local(), before, "{write} followed a link on the server");
    }
}

#[test]
fn a_write_on_a_server_runs_beside_a_local_job_in_its_held_folder() {
    for swap in [false, true] {
        for write in ["duplicate", "link", "permissions"] {
            let server = Server::nfs();
            let (item, local) = (server.share.join("deep/item"), server.local());
            let mut beside = Beside::copy(&server.d.join("from/folder"), &server.d.join("dst"));
            if swap {
                server.swap_once_taken();
            }
            let said = {
                let _quiet = Quiet::below(&server.share);
                beside.start(write, &[&item], &server.share.join("deep"))
            };
            assert!(!said.contains("already running"), "{write}: {said}");
            assert!(beside.ops.live.running().is_some(), "{write} on a server holds the shared slot");
            let other = server.d.join("local/b/other");
            std::fs::write(&other, "other").unwrap();
            let mut busy = Vec::new();
            start_duplicate(&mut busy, &mut beside.ops, &s(&other), 0);
            assert!(String::from_utf8_lossy(&busy).contains("already running"), "a duplicate beside the {write}");
            let said = beside.finish(None);
            println!("{write} swap {swap}: {said}");
            assert_eq!(server.local(), local.clone(), "{write} followed the new link");
            if write == "permissions" {
                let at = server.share.join(if swap { "saved/item" } else { "deep/item" });
                assert_eq!(mode(&at) == 0o600, !swap, "{said}");
            }
        }
    }
}

#[test]
fn a_folder_swapped_after_the_gate_stops_the_write() {
    for write in WRITES.into_iter().filter(|write| *write != "delete") {
        let d = TestDir::new("opscope-writes-swap");
        let _trash = TrashRoot::set(d.dir("trash"));
        let (a, b, dst) = (d.dir("a"), d.dir("b"), d.dir("dst"));
        for folder in ["a", "b"] {
            file(&d, &format!("{folder}/x.txt"));
        }
        let (current, next) = (d.join("current"), d.join("next"));
        symlink(&b, &current).unwrap();
        symlink(&a, &next).unwrap();
        let before = (tree(&a), tree(&b));
        let mut beside = Beside::copy(&a, &dst);
        let name = current.clone();
        at_handoff(move || std::fs::rename(next, name).unwrap());
        let source = if write == "link" { file(&d, "free/y.txt") } else { current.join("x.txt") };
        let said = admitted(&mut beside, write, &source, &current);
        assert!(said.contains("changed while another job runs"), "{write}: {said}");
        assert_eq!((tree(&a), tree(&b)), before, "{write} wrote through the new link");
    }
}

#[test]
fn a_new_name_meets_a_job_that_uses_it() {
    let d = TestDir::new("opscope-writes-names");
    let _trash = TrashRoot::set(d.dir("trash"));
    let (src, item, plain) = (file(&d, "src/in/b.txt"), file(&d, "other/a.txt"), d.dir("plain"));
    let dst = d.dir("dst");
    symlink(&dst, d.join("to-dst")).unwrap();
    let copy = || Beside::copy(&src, &dst);
    for dest in [&dst, &d.dir("dst/below"), &d.join("to-dst")] {
        copy().refuses("link", &item, dest);
    }
    // The name the job reads is the name this link would get; any other name beside it is free.
    copy().refuses("link", &file(&d, "same/B.txt"), &d.join("src/in"));
    admitted(&mut copy(), "link", &item, &d.join("src/in"));
    for answer in [r#"{"collide":"keep","collideId":7}"#, r#"{"collide":"replace","collideId":7}"#, r#"{"fat":"rename"}"#] {
        for (dest, refused) in [(d.join("src/in"), true), (plain.clone(), false)] {
            let (mut beside, mut out) = (copy(), Vec::new());
            start_link(&mut out, &mut beside.ops, "relative", vec![s(&item)], &s(&dest), Ask::parse(answer));
            assert_eq!(String::from_utf8_lossy(&out).contains("already running"), refused, "{answer} {}", dest.display());
            beside.finish(None);
            let _ = std::fs::remove_file(plain.join("a.txt"));
        }
    }
    // A name too long for its extension loses its end instead, so the copy's number changes what is cut.
    let long = format!("a.{}", "e".repeat(246));
    let cut = format!("a.{} copy 10", "e".repeat(245));
    file(&d, &format!("long/{long}"));
    for (name, folder, refused) in [
        ("other/a.txt", "other/A copy.txt", true), ("other/a.txt", "other/a copy 7.txt", true), ("other/a.txt", "other/b copy.txt", false),
        (&format!("long/{long}"), &format!("long/{cut}"), true),
    ] {
        let mut beside = Beside::copy(&src, &d.dir(folder));
        if refused {
            beside.refuses("duplicate", &d.join(name), &plain);
        } else {
            admitted(&mut beside, "duplicate", &d.join(name), &plain);
        }
    }
}

#[test]
fn a_write_that_uses_the_trash_waits_for_a_job_in_it() {
    let d = TestDir::new("opscope-writes-trash");
    let trash = d.dir("trash");
    let _root = TrashRoot::set(trash.clone());
    let (item, dst, plain) = (file(&d, "other/a.txt"), d.dir("dst"), d.dir("plain"));
    let inside = file(&d, "trash/files/x");
    for mut beside in [Beside::copy(&inside, &dst), Beside::copy(&file(&d, "src/b"), &trash.join("files")), Beside::copy(&trash, &dst)] {
        beside.refuses("trash", &item, &plain);
        for answer in [r#"{"collide":"replace","collideId":7}"#, r#"{"collide":"merge","collideId":7,"inner":"replace"}"#] {
            let mut out = Vec::new();
            start_link(&mut out, &mut beside.ops, "relative", vec![s(&item)], &s(&plain), Ask::parse(answer));
            assert!(String::from_utf8_lossy(&out).contains("already running"), "{answer}");
        }
        admitted(&mut beside, "permissions", &item, &plain);
    }
}

#[test]
fn a_selection_nobody_can_check_waits_and_an_idle_app_looks_nothing_up() {
    let d = TestDir::new("opscope-writes-many");
    let _trash = TrashRoot::set(d.dir("trash"));
    let (src, dst, many) = (d.dir("src"), d.dir("dst"), d.dir("many"));
    let spread: Vec<String> = (0..=FOLDERS).map(|i| s(&many.join(format!("{i}/x")))).collect();
    let refused = |out: Vec<u8>| assert!(String::from_utf8_lossy(&out).contains("already running"), "{}", String::from_utf8_lossy(&out));
    for paths in [spread, vec![], vec!["relative.txt".into()], vec!["/".into()], vec![s(&many), "/".into()]] {
        let mut beside = Beside::copy(&src, &dst);
        walk::RESOLVE_CALLS.with(|calls| calls.set(0));
        let (mut trash, mut link, mut chmod) = (Vec::new(), Vec::new(), Vec::new());
        start_trash(&mut trash, &mut beside.ops, paths.clone(), 0, 0);
        start_link(&mut link, &mut beside.ops, "relative", paths.clone(), &s(&many), Ask::default());
        let modes = vec!["600".into(); paths.len()];
        do_permissions_batch(&mut chmod, &mut beside.ops, paths.clone(), modes, 1);
        [trash, link, chmod].into_iter().for_each(refused);
        if paths.len() > FOLDERS {
            assert_eq!(walk::RESOLVE_CALLS.with(|calls| calls.get()), 0, "the count alone refuses");
        }
    }
    // One lookup for each folder, however many items either side names there.
    let sources = (0..50_000).map(|i| src.join(format!("f{i:05}"))).collect();
    let mut beside = Beside::job(Some(copy_work(sources, dst, false)));
    for (last, refused) in [("g", false), ("F49999", true)] {
        let paths: Vec<String> = (0..15_000).map(|i| s(&src.join(format!("g{i:05}")))).chain([s(&src.join(last))]).collect();
        walk::RESOLVE_CALLS.with(|calls| calls.set(0));
        let (mut out, modes) = (Vec::new(), vec!["600".into(); paths.len()]);
        do_permissions_batch(&mut out, &mut beside.ops, paths, modes, 1);
        assert_eq!(String::from_utf8_lossy(&out).contains("already running"), refused, "{last}");
        assert!(walk::RESOLVE_CALLS.with(|calls| calls.get()) <= 3);
    }
    let gone = file(&d, "many/gone.txt");
    let name = gone.clone();
    at_handoff(move || std::fs::remove_file(name).unwrap());
    assert!(beside.start("trash", &[&gone], &many).contains("trashstarted"), "a Trash beside a job of many files");
    beside.finish(None);
    beside.ops.jobs.rows.clear();
    let item = file(&d, "many/idle.txt");
    walk::RESOLVE_CALLS.with(|calls| calls.set(0));
    admitted(&mut beside, "permissions", &item, &many);
    assert_eq!(walk::RESOLVE_CALLS.with(|calls| calls.get()), 0, "without a job nothing is looked up");
}
