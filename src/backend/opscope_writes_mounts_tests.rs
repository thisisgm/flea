use super::tests::{copy_work, push_job, s};
use super::writes::{touch_meets_a_job, Touch};
use super::*;
use crate::backend::opsdispatch::{do_undo, report_op, start_duplicate};
use crate::backend::testdir::TestDir;
use std::sync::mpsc::channel;
use std::time::Duration;

struct Quiet;

impl Quiet {
    fn below(server: PathBuf) -> Self {
        walk::set_forbid_probe(Some(server));
        Self
    }
}

impl Drop for Quiet {
    fn drop(&mut self) {
        walk::set_forbid_probe(None);
    }
}

fn copying(sources: Vec<PathBuf>, dest: &Path) -> Ops {
    let mut ops = Ops::new(channel().0);
    push_job(&mut ops, 1, "copy", State::Running, Some(copy_work(sources, dest.to_path_buf(), false)));
    ops
}

fn items(items: &[&Path]) -> Touch {
    Touch { items: items.iter().map(|item| item.to_path_buf()).collect(), ..Touch::default() }
}

#[test]
fn a_server_is_judged_by_its_mount_and_never_asked() {
    let d = TestDir::new("opscope-writes-server");
    let root = d.path().canonicalize().unwrap();
    for name in ["here", "net/nas", "net/cam", "auto", "twin"] {
        d.dir(name);
    }
    let (file, local) = (d.file("here/f.txt", "f"), root.join("here"));
    let (nas, cam, auto, twin) = (root.join("net/nas"), root.join("net/cam"), root.join("auto"), root.join("twin"));
    let table = MountTable::parse(&format!(
        "1 0 8:1 / / rw - ext4 /dev/vda rw\n\
         2 1 0:91 / {} rw - fuse.sshfs nas:/ rw\n\
         3 1 0:92 / {} rw - fuse.sshfs cam:/ rw\n\
         4 1 0:93 / {} rw - autofs systemd-1 rw\n\
         5 1 8:1 {} {} rw - ext4 /dev/vda rw\n",
        nas.display(),
        cam.display(),
        auto.display(),
        local.display(),
        twin.display(),
    ));
    let _quiet = Quiet::below(root.join("net/nas"));
    let ops = copying(vec![nas.join("film.mkv")], &nas.join("films"));
    for (item, blocked) in [
        (file.as_path(), false),
        (&nas.join("other.txt"), true),
        (&cam.join("other.txt"), false),
        (&root.join("net"), true),
        (&auto.join("x"), true),
        (&twin.join("f.txt"), true),
    ] {
        assert_eq!(touch_meets_a_job(&ops, &items(&[item]), &table), blocked, "{}", item.display());
    }
    // Links made on the server, or a Trash there, meet the job as well; one local item in the selection changes nothing.
    let into = Touch { made: Some((nas.join("links"), vec!["f".into()])), ..items(&[&file]) };
    let trash = Touch { folders: vec![nas.join(".Trash-1000")], ..items(&[&file]) };
    assert!(touch_meets_a_job(&ops, &into, &table) && touch_meets_a_job(&ops, &trash, &table));
    assert!(touch_meets_a_job(&ops, &items(&[&file, &nas.join("other.txt")]), &table));
}

#[test]
fn no_known_item_and_too_many_folders_wait() {
    let d = TestDir::new("opscope-writes-many");
    let (src, dst, many) = (d.dir("src"), d.dir("dst"), d.dir("many"));
    let ops = copying((0..50_000).map(|i| src.join(format!("f{i:05}"))).collect(), &dst);
    let table = mount_table().unwrap();
    let blocks = |paths: Vec<PathBuf>| touch_meets_a_job(&ops, &Touch { items: paths, ..Touch::default() }, &table);
    assert!(blocks(Vec::new()) && blocks(vec![PathBuf::new()]) && blocks(vec!["relative.txt".into()]) && blocks(vec!["/".into()]));

    // One lookup per folder, however many items each side names.
    walk::RESOLVE_CALLS.with(|calls| calls.set(0));
    assert!(!blocks((0..15_000).map(|i| many.join(format!("g{i:05}"))).collect()));
    assert!(walk::RESOLVE_CALLS.with(|calls| calls.get()) <= 3);
    assert!(!blocks((0..15_000).map(|i| src.join(format!("g{i:05}"))).collect()));
    assert!(blocks((0..15_000).map(|i| src.join(format!("g{i:05}"))).chain([src.join("F49999")]).collect()));
    walk::RESOLVE_CALLS.with(|calls| calls.set(0));
    assert!(blocks((0..1_001).map(|i| many.join(format!("{i}/x"))).collect()));
    assert_eq!(walk::RESOLVE_CALLS.with(|calls| calls.get()), 0);

    let idle = Ops::new(channel().0);
    assert!(!blocks_items(&idle, &[many.join("absent/x")]));
    assert_eq!(walk::RESOLVE_CALLS.with(|calls| calls.get()), 0, "without a job nothing is looked up");
}

#[test]
fn a_copy_that_ends_after_a_duplicate_is_undone_first() {
    let d = TestDir::new("opscope-writes-undo");
    let (dst, _other, _src) = (d.dir("dst"), d.dir("other"), d.dir("src"));
    let (item, source) = (d.file("other/a.txt", "a"), d.file("src/b.txt", "b"));
    let (tx, rx) = channel();
    let mut ops = Ops::new(tx);
    push_job(&mut ops, 1, "copy", State::Running, Some(copy_work(vec![source.clone()], dst.clone(), false)));
    let mut out = Vec::new();
    start_duplicate(&mut out, &mut ops, &s(&item), 0);
    report_op(&mut out, &mut ops, rx.recv_timeout(Duration::from_secs(10)).expect("the duplicate ends"));
    let (made, copied) = (d.join("other/a copy.txt"), dst.join("b.txt"));
    assert!(made.exists());
    do_undo(&mut out, &mut ops);
    assert!(String::from_utf8_lossy(&out).contains("already running") && made.exists(), "Undo waits for the copy");

    std::fs::copy(&source, &copied).unwrap();
    let held = crate::backend::undo::ItemIdentity::inspect(&source).unwrap();
    let step = crate::backend::undo::copied(&source, &copied, held).unwrap();
    ops.journal.push(crate::backend::undo::Entry { op: "copy".into(), steps: vec![step] });
    ops.jobs.rows[0].state = State::Done;
    do_undo(&mut out, &mut ops);
    assert!(!copied.exists() && made.exists());
    do_undo(&mut out, &mut ops);
    assert!(!made.exists() && item.exists());
}

#[test]
fn a_disk_also_mounted_whole_blocks_only_what_reaches_it_there() {
    let d = TestDir::new("opscope-writes-btrfs");
    let root = d.path().canonicalize().unwrap();
    for name in ["home/src", "home/dst", "home/other", "run/top/@home/other", "run/top/@home/src", "log"] {
        d.dir(name);
    }
    let (home, run) = (root.join("home"), root.join("run"));
    let top = run.join("top");
    let table = MountTable::parse(&format!(
        "1 0 0:32 /@ / rw - btrfs /dev/vda rw\n\
         2 1 0:32 /@home {} rw - btrfs /dev/vda rw\n\
         3 1 0:32 /@log {} rw - btrfs /dev/vda rw\n\
         4 1 0:58 / {} rw - tmpfs run rw\n\
         5 4 0:32 / {} rw - btrfs /dev/vda rw\n",
        home.display(),
        root.join("log").display(),
        run.display(),
        top.display(),
    ));
    let mut ops = copying(vec![home.join("src")], &home.join("dst"));
    for (item, blocked) in [
        (home.join("other/a"), false),
        (root.join("log/a"), false),
        (home.join("src/a"), true),
        (top.join("@home/src"), true),
        (top.join("@home/other/a"), true),
        (top.clone(), true),
        (run.clone(), true),
    ] {
        assert_eq!(touch_meets_a_job(&ops, &items(&[&item]), &table), blocked, "{}", item.display());
    }
    assert!(!blocks_in(&ops, (&home.join("other"), None, Some("new"), None), &table));
    assert!(blocks_in(&ops, (&top.join("@home/other"), None, Some("new"), None), &table));
    // The job is the side on the whole disk, or takes it along with a folder above it.
    for source in [top.join("@home/src"), run] {
        ops.jobs.rows[0].work = Some(copy_work(vec![source], home.join("dst"), false));
        assert!(touch_meets_a_job(&ops, &items(&[&home.join("other/a")]), &table));
    }
}
