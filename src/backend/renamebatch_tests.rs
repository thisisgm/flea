// What one batch asks a mount, and how the workers share the items.
use super::fake::{no_threads, serve, Kind};
use super::*;
use crate::backend::iomount;
use crate::backend::renamecompat::{
    case_twin_move, test_fail_hard_link, test_fail_hard_link_probe, test_fail_twin_back, ENOSYS, EPERM,
};
use crate::backend::testdir::TestDir;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::sync::Barrier;
use std::thread::current;
use std::time::Duration;

fn read(path: PathBuf) -> String {
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn a_name_taken_at_the_last_moment_and_a_second_name_of_one_file_are_kept() {
    let d = TestDir::new("batch-taken");
    let (from, to) = (d.file("from", "mine"), d.file("to", "theirs"));
    let twin = d.join("twin");
    std::fs::hard_link(&from, &twin).unwrap();
    let batch = RenameBatch::default();
    for refusing in [false, true] {
        let _server = refusing.then(|| serve(None, 0, false));
        batch.rename(&from, &to, true).expect_err("taken");
        batch.rename(&from, &twin, true).expect_err("the same file");
        assert_eq!((read(from.clone()), read(to.clone()), read(twin.clone())), ("mine".into(), "theirs".into(), "mine".into()));
    }
}

#[test]
fn a_taken_name_on_sshfs_does_not_end_hard_links_for_the_batch() {
    let d = TestDir::new("batch-eperm");
    let (a, b, taken) = (d.file("a", "a"), d.file("b", "b"), d.file("taken", "theirs"));
    let held = serve(None, 0, true);
    let batch = RenameBatch::default();
    let error = batch.rename(&a, &taken, true).expect_err("taken");
    assert_eq!(error.path, taken.to_string_lossy());
    batch.rename(&b, &d.join("b2"), true).unwrap();
    assert_eq!((read(a), read(taken), read(d.join("b2"))), ("a".into(), "theirs".into(), "b".into()));
    assert_eq!((held.0.count(Kind::Flag), held.0.count(Kind::Probe), held.0.count(Kind::Plain)), (1, 0, 0));
}

#[test]
fn a_mount_without_links_is_asked_for_one_once_unless_it_answers_eperm() {
    for code in [EPERM, EOPNOTSUPP, ENOSYS] {
        let d = TestDir::new("batch-linkless");
        let held = serve(Some(code), 0, false);
        let batch = RenameBatch::default();
        for name in ["a", "b", "c"] {
            batch.rename(&d.file(name, name), &d.join(&format!("{name}2")), true).unwrap();
        }
        let asked = [Kind::Flag, Kind::Link, Kind::Probe, Kind::Plain].map(|kind| held.0.count(kind));
        // EPERM never ends hard links: each file asks and has its own probe, beside the one with a fresh file.
        let want = if code == EPERM { ([1, 3, 4, 3], LinkSupport::Unknown) } else { ([1, 1, 1, 3], LinkSupport::Unsupported) };
        assert_eq!((asked, batch.links.support()), want, "code {code}");
    }
}

#[test]
fn a_link_refused_for_one_item_does_not_end_hard_links_for_the_batch() {
    for code in [EPERM, EOPNOTSUPP, ENOSYS] {
        for symlink in [false, true] {
            let d = TestDir::new("batch-one-refused");
            let work = d.dir("work");
            let (odd, own, taken) = (work.join("odd"), d.file("work/b", "b"), work.join("b2"));
            if symlink {
                std::os::unix::fs::symlink("nowhere", &odd).unwrap();
            } else {
                d.file("work/odd", "odd");
            }
            let held = serve(None, 0, false);
            held.0.refuse("odd", code);
            held.0.take_late(&taken);
            let batch = RenameBatch::default();
            batch.rename(&odd, &work.join("odd2"), true).unwrap();
            assert_eq!(batch.links.support(), LinkSupport::Supported);
            let answer = batch.rename(&own, &taken, true).map_err(|error| error.msg);
            let exists = from_io("rename", "", &std::io::Error::from_raw_os_error(EEXIST)).msg;
            assert_eq!((answer, read(taken)), (Err(exists), "other".into()), "code {code}, symlink: {symlink}");
            assert_eq!((read(own), held.0.names(Kind::Plain)), ("b".into(), vec!["odd2".to_string()]));
            let probes = if code == EPERM { 2 } else { 1 };
            assert_eq!(held.0.count(Kind::Probe), probes);
            assert_eq!(std::fs::read_dir(&work).unwrap().count(), 3, "no probe files left");
            batch.rename(&d.file("work/odd", "odd"), &work.join("odd3"), true).unwrap();
            assert_eq!(held.0.count(Kind::Probe), probes + usize::from(code == EPERM));
            assert_eq!(held.0.count(Kind::ProbeCreate), 1, "later refusals skip the fresh probe");
        }
    }
}

#[test]
fn an_inconclusive_probe_leaves_support_unknown_and_is_used_only_once() {
    for create_refused in [true, false] {
        let d = TestDir::new("batch-probe-inconclusive");
        let work = d.dir("work");
        let held = serve(None, 0, false);
        held.0.refuse("a", EOPNOTSUPP);
        held.0.refuse("b", ENOSYS);
        if create_refused {
            held.0.refuse_probe_create();
        } else {
            test_fail_hard_link_probe(Some(libc::EACCES));
        }
        let batch = RenameBatch::default();
        let (a, b, c) = (d.file("work/a", "a"), d.file("work/b", "b"), d.file("work/c", "c"));
        assert!(!batch.atomic(&a, &work.join("a2"), true, true).unwrap());
        assert_eq!(batch.links.support(), LinkSupport::Unknown);
        assert!(!batch.atomic(&b, &work.join("b2"), true, true).unwrap());
        assert_eq!(batch.links.support(), LinkSupport::Unknown);
        assert!(batch.atomic(&c, &work.join("c2"), true, true).unwrap());
        assert_eq!(held.0.count(Kind::ProbeCreate), 1, "no further probe tried");
        assert_eq!(std::fs::read_dir(&work).unwrap().count(), 3, "no probe files left");
    }
}

#[test]
fn ambiguous_eperm_preserves_a_name_taken_during_the_probe() {
    for supported in [false, true] {
        for (probe, errno) in [(None, EEXIST), (Some(libc::EACCES), EPERM)] {
            let d = TestDir::new("batch-eperm-late");
            let work = d.dir("work");
            let (from, to) = (d.file("work/a", "mine"), work.join("b"));
            let held = serve(None, 0, false);
            let batch = RenameBatch::default();
            if supported {
                batch.rename(&d.file("work/seed", "seed"), &work.join("s"), true).unwrap();
            }
            held.0.take_late(&to);
            test_fail_hard_link(Some(EPERM));
            test_fail_hard_link_probe(probe);
            let error = batch.rename(&from, &to, true).expect_err("ambiguous EPERM");
            assert_eq!(error.msg, from_io("rename", "", &std::io::Error::from_raw_os_error(errno)).msg);
            assert_eq!((held.0.count(Kind::Plain), held.0.count(Kind::ProbeCreate)), (0, 0));
            assert_eq!((read(from), read(to)), ("mine".into(), "other".into()));
            let left = std::fs::read_dir(&work).unwrap().count();
            assert_eq!(left, 2 + usize::from(supported), "no probe files left");
        }
    }
}

#[test]
fn the_first_answer_about_links_stays_for_the_batch() {
    for first in [LinkSupport::Unsupported, LinkSupport::Supported] {
        let links = BatchLinks::default();
        links.learn(LinkSupport::Unknown);
        assert_eq!(links.support(), LinkSupport::Unknown);
        for seen in [first, LinkSupport::Supported, LinkSupport::Unsupported, LinkSupport::Unknown] {
            links.learn(seen);
            assert_eq!(links.support(), first, "after {seen:?}");
        }
    }
}

#[test]
fn a_real_link_keeps_later_files_on_the_exclusive_path() {
    let d = TestDir::new("batch-link-proven");
    let held = serve(None, 0, false);
    let batch = RenameBatch::default();
    let seed = d.file("seed", "seed");
    let s = d.join("s");
    batch.rename(&seed, &s, true).unwrap();

    let odd = d.file("odd", "odd");
    let odd2 = d.join("odd2");
    held.0.refuse("odd", EPERM);
    test_fail_hard_link_probe(Some(EPERM));
    batch.rename(&odd, &odd2, true).unwrap();

    let (b, b2) = (d.file("b", "mine"), d.join("b2"));
    held.0.take_late(&b2);
    let error = batch.rename(&b, &b2, true).expect_err("taken");
    assert_eq!(error.msg, from_io("rename", "", &std::io::Error::from_raw_os_error(EEXIST)).msg);
    assert_eq!((read(b), read(b2), read(s), read(odd2)), ("mine".into(), "other".into(), "seed".into(), "odd".into()));
    assert_eq!(held.0.names(Kind::Link), ["s", "odd2", "b2"]);
    assert_eq!(held.0.names(Kind::Plain), ["odd2"]);
    assert_eq!(held.0.count(Kind::ProbeCreate), 0);
    assert_eq!(batch.links.support(), LinkSupport::Supported);
}

#[test]
fn a_single_rename_does_not_probe_mount_support() {
    for code in [EOPNOTSUPP, ENOSYS] {
        let d = TestDir::new("single-rename-link-refused");
        let held = serve(Some(code), 0, false);
        rename_path(&d.file("a", "a"), &d.join("b")).unwrap();
        assert_eq!([Kind::Link, Kind::ProbeCreate, Kind::Probe, Kind::Plain].map(|kind| held.0.count(kind)), [1, 0, 0, 1]);
    }
}

#[test]
fn workers_run_together_and_answer_in_order() {
    let together = Barrier::new(3);
    let (done, error) = side_by_side(3, &[1, 2, 3], |n| {
        together.wait();
        Ok::<_, ()>(*n)
    });
    assert_eq!((done, error), (vec![1, 2, 3], None));
}

#[test]
fn after_an_error_what_runs_ends_and_the_rest_is_not_taken() {
    let together = Barrier::new(3);
    let items: Vec<usize> = (0..2_000).collect();
    let (done, error) = side_by_side(3, &items, |n| {
        if *n < 3 {
            together.wait();
        }
        if *n == 0 {
            return Err(*n);
        }
        std::thread::sleep(Duration::from_millis(5));
        Ok(*n)
    });
    assert_eq!((error, &done[..2]), (Some(0), &[1, 2][..]));
    assert!(done.len() < 1_000, "{} items were taken after the error", done.len());
}

thread_local! {
    static BEFORE_CLAIM_UPDATE: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
}

pub(super) fn before_claim_update() {
    if let Some(hook) = BEFORE_CLAIM_UPDATE.with(|slot| slot.borrow_mut().take()) {
        hook();
    }
}

#[test]
fn a_worker_paused_before_claiming_cannot_take_work_after_stop() {
    let queue = AtomicUsize::new(0);
    let (paused, resume) = (std::sync::Arc::new(Barrier::new(2)), std::sync::Arc::new(Barrier::new(2)));
    std::thread::scope(|scope| {
        let failed_index = claim(&queue, 3);
        let worker = scope.spawn(|| {
            let (paused, resume) = (paused.clone(), resume.clone());
            BEFORE_CLAIM_UPDATE.with(|slot| slot.replace(Some(Box::new(move || {
                paused.wait();
                resume.wait();
            }))));
            claim(&queue, 3)
        });
        paused.wait();
        stop(&queue);
        resume.wait();
        assert_eq!(worker.join().unwrap(), None);
        assert_eq!(failed_index, Some(0));
    });
    assert_eq!(queue.into_inner(), STOP_BIT | 1);
}

#[test]
fn no_more_threads_start_than_there_are_items() {
    let home = current().id();
    let nothing: [u8; 0] = [];
    assert_eq!(side_by_side(8, &nothing, |n| Ok::<_, ()>(*n)), (vec![], None));
    assert_eq!(side_by_side(8, &[1], |_| Ok::<_, ()>(current().id())), (vec![home], None));
    // With three workers for three items, each has one when all three are at the barrier.
    let together = Barrier::new(3);
    let (ids, _) = side_by_side(8, &[1, 2, 3], |_| {
        together.wait();
        Ok::<_, ()>(current().id())
    });
    assert!(ids.contains(&home) && ids[0] != ids[1] && ids[1] != ids[2] && ids[0] != ids[2]);
}

#[test]
fn a_system_that_refuses_threads_still_gets_every_item_done() {
    let home = current().id();
    no_threads(true);
    let (ids, error) = side_by_side(8, &[1, 2, 3, 4], |_| Ok::<_, ()>(current().id()));
    no_threads(false);
    assert_eq!((ids, error), (vec![home; 4], None));
}

#[test]
fn nothing_else_is_asked_until_the_first_item_has_its_answer() {
    let asked = AtomicUsize::new(0);
    let (done, error) = first_alone(8, &[1, 2, 3], |n| {
        asked.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(20));
        if *n == 1 { Err("silent") } else { Ok(*n) }
    });
    assert_eq!((done, error, asked.into_inner()), (vec![], Some("silent"), 1));
    let (done, error) = first_alone(8, &[1, 2, 3], |n| Ok::<_, ()>((*n, asked_from(*n))));
    assert_eq!((done.len(), error, done[0].1), (3, None, current().id()));
}

fn asked_from(_: i32) -> std::thread::ThreadId {
    current().id()
}

#[test]
fn case_twins_never_share_a_temp_name() {
    let d = TestDir::new("batch-twin");
    let from = d.file("a", "a");
    let twin = d.join("A");
    std::fs::hard_link(&from, &twin).unwrap();
    let temps = [(); 2].map(|()| {
        test_fail_twin_back();
        case_twin_move(&from, &twin).expect_err("a real second name");
        let mut left = std::fs::read_dir(d.path()).unwrap().map(|entry| entry.unwrap().path());
        let temp = left.find(|path| path.to_string_lossy().contains(".flea-case-")).unwrap();
        std::fs::rename(&temp, &from).unwrap();
        temp
    });
    assert_ne!(temps[0], temps[1]);
}

#[test]
fn names_a_server_may_take_for_one_are_not_apart() {
    let set = |names: &[&str]| names.iter().map(|name| Path::new("/s").join(name)).collect::<BTreeSet<_>>();
    let old = set(&["a", "b"]);
    assert!(names_apart(&old, &set(&["c", "d"]), 2));
    for pair in [["Foo", "FOO"], ["caf\u{e9}", "cafe\u{301}"], ["stra\u{df}e", "STRASSE"], ["foo", "foo."], ["B", "c"]] {
        assert!(!names_apart(&old, &set(&pair), 2), "{pair:?}");
    }
    assert!(!names_apart(&set(&["seed", "Foo", "FOO"]), &set(&["s", "x", "y"]), 3));
    let raw = BTreeSet::from([PathBuf::from("/s").join(OsStr::from_bytes(b"col\xff"))]);
    assert!(!names_apart(&raw, &set(&["c"]), 1) && !names_apart(&set(&["c"]), &raw, 1));
}

#[test]
fn only_nfs_and_sshfs_are_asked_side_by_side() {
    let d = TestDir::new("batch-kinds");
    for (kind, many) in [("nfs4", 8), ("fuse.sshfs", 8), ("ext4", 1), ("fuseblk", 1), ("cifs", 1), ("fuse.gvfsd-fuse", 1)] {
        let at = d.path().display();
        let _mount = iomount::test_hold_body(format!("1 0 0:99 / {at} rw - {kind} server:/export rw\n"));
        assert_eq!((workers_for(d.path(), 20), workers_for(d.path(), 1)), (many, 1), "{kind}");
    }
}
