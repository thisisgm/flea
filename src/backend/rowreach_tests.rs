// A server under a local folder: the same rows while it answers, one short wait and a capped number of readers when it does not.
use super::*;
use crate::backend::events::channel;
use crate::backend::iomount::{test_hold_body, STUCK_TTL};
use crate::backend::meta::{stat_all, stat_all_btime, stat_range};
use crate::backend::testdir::TestDir;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

fn with_server(mount: &Path) -> String {
    let disk = "1 0 8:1 / / rw - ext4 /dev/a rw";
    format!("{disk}\n30 1 0:45 / {} rw - fuse.sshfs h:/ rw\n", mount.display())
}

fn asked(mount: &Path) -> bool {
    servers().contains_key(mount)
}

fn returned(mount: &Path) {
    while servers()[mount].readers > 0 {
        std::thread::yield_now();
    }
}

#[test]
fn a_server_that_answers_gives_the_rows_a_disk_gives() {
    let d = TestDir::new("rowreach-same");
    let share = d.dir("share");
    d.file("share/inner.txt", "inner");
    d.file("local.txt", "local");
    std::os::unix::fs::symlink(&share, d.join("to-share")).unwrap();
    let mut folder = Listing::new();
    folder.push("share", true);
    folder.push("local.txt", false);
    folder.push_entry("to-share", false, true);
    // Recents names its files by path, and an open folder inside this one does too.
    let mut nested = Listing::new();
    nested.push("share/inner.txt", false);
    nested.push("local.txt", false);
    let read = |l: &Listing| {
        let rows = stat_range(d.path(), l, 0, l.len()).0.into_iter();
        let rows: Vec<_> = rows
            .map(|m| (m.ino, m.birth, m.size, m.mtime, m.mode, m.target_is_dir, m.target, m.dev))
            .collect();
        let sizes = stat_all(d.path(), l).0.into_iter().map(|s| (s.size, s.mtime));
        (rows, sizes.collect::<Vec<_>>(), stat_all_btime(d.path(), l).0)
    };
    let disk = (read(&folder), read(&nested));
    assert!(disk.0 .0[2].5 && !asked(&share), "the link leads to a folder and no server was asked");
    let _body = test_hold_body(with_server(&share));
    assert_eq!(read(&nested), disk.1);
    assert!(asked(&share), "the file on the server went through its reader");
    assert_eq!(read(&folder), disk.0);
    let reach = Reach::of(d.path(), &folder, 0..3).unwrap();
    let above = format!("../{}/share", d.path().file_name().unwrap().exact_text());
    for text in [&*share.exact_text(), "share", "share/inner.txt", "to-share/inner.txt", &above, "", "\u{fffd}"] {
        assert!(reach.leads_away("to-share", text), "{text:?} leads to the server");
    }
    for text in ["local.txt", ".", "..", "missing", "/"] {
        assert!(!reach.leads_away("to-share", text), "{text:?} stays on the disk");
    }
}

#[test]
fn a_pool_or_a_disk_is_never_asked_through_a_reader() {
    let d = TestDir::new("rowreach-pool");
    let pool = d.dir("pool");
    let mut l = Listing::new();
    l.push("pool", true);
    let _body = test_hold_body(with_server(&pool).replace("fuse.sshfs", "fuse.mergerfs"));
    assert!(Reach::of(d.path(), &l, 0..1).is_none());
    assert_ne!(stat_range(d.path(), &l, 0, 1).0[0].mode, 0);
    assert!(!asked(&pool));
}

#[test]
fn a_silent_server_holds_two_reads_and_names_the_folder_once_when_it_answers() {
    let (events, told) = channel();
    tell(events);
    let d = TestDir::new("rowreach-silent");
    let (mount, folder) = (d.dir("share"), d.path());
    let (reads, (release, held)) = (Arc::new(AtomicUsize::new(0)), mpsc::channel::<()>());
    let held = Arc::new(Mutex::new(held));
    let ask = || {
        let (reads, held) = (Arc::clone(&reads), Arc::clone(&held));
        let jobs = vec![(mount.clone(), ())];
        read(folder, Some(folder), jobs, move |_, (), _| {
            reads.fetch_add(1, Ordering::SeqCst);
            // The channel closes when the server answers again.
            let _ = held.lock().map(|held| held.recv());
            7u8
        })
    };
    let began = Instant::now();
    assert_eq!(ask(), [None]);
    assert!(began.elapsed() >= FIRST_WAIT);
    let known = Instant::now();
    (0..20).for_each(|_| assert_eq!(ask(), [None]));
    assert!(known.elapsed() < FIRST_WAIT, "a server known to be silent costs one short wait");
    assert_eq!(reads.load(Ordering::SeqCst), 2, "a silent server holds no more reads");
    assert!(!iomount::is_stuck(&mount, STUCK_TTL), "a copy, an Undo or a thumbnail is not refused for it");
    // Another call that waited its whole five seconds marks the mount, and that mark stays its own.
    iomount::mark_stuck(&mount);
    // Other tests tell their own folders on the same channel.
    let named = |event: Event| matches!(event, Event::PollChanged(path) if path == folder);
    let mut heard = std::iter::from_fn(|| told.try_recv().ok());
    assert!(!heard.any(named), "nothing is told while the server is silent");
    drop(release);
    let next = || told.recv_timeout(CALL_DEADLINE).expect("the read that returns tells the loop");
    while !named(next()) {}
    returned(&mount);
    assert!(!heard.any(named) && iomount::is_stuck(&mount, STUCK_TTL));
    assert_eq!(ask(), [Some(7)]);
}

#[test]
fn a_late_server_is_waited_for_after_one_miss_whatever_its_cache_answers() {
    let d = TestDir::new("rowreach-late");
    let mount = d.path().to_path_buf();
    let ask = |late: Duration| {
        let jobs = vec![(mount.clone(), late)];
        read(Path::new("/"), None, jobs, |_, late, _| {
            std::thread::sleep(*late);
            7u8
        })
    };
    let late = FIRST_WAIT + Duration::from_millis(50);
    assert_eq!(ask(late), [None]);
    returned(&mount);
    assert_eq!(ask(Duration::ZERO), [Some(7)]);
    assert_eq!(ask(late), [Some(7)], "a quick answer takes nothing from the longer wait");
}

#[test]
fn a_late_failure_is_no_answer_of_the_server() {
    let d = TestDir::new("rowreach-dead");
    // Nothing answers at this path, as on a soft mount whose server is gone.
    let mount = d.path().join("gone");
    let ask = |fails_after: Duration| {
        let jobs = vec![(mount.clone(), fails_after)];
        read(d.path(), Some(d.path()), jobs, |_, after, _| std::thread::sleep(*after))
    };
    assert_eq!(ask(FIRST_WAIT + Duration::from_millis(50)), [None]);
    returned(&mount);
    assert!(servers()[&mount].missed.contains(d.path()), "the folder still waits for the server");
    assert_eq!(ask(SILENT_WAIT * 3), [None], "a dead server gets the short wait, not the doubled one");
    returned(&mount);
    // It answers again.
    std::fs::create_dir(&mount).unwrap();
    assert_eq!(ask(Duration::ZERO), [Some(())]);
    assert!(servers()[&mount].missed.is_empty());
}

#[test]
fn every_stall_notes_the_folder_whatever_the_wait_has_grown_to() {
    let mount = Path::new("/rowreach-stalls");
    let folder = Path::new("/rowreach-stalls-shown");
    let waits = [500, 1000, 2000, 4000, 5000, 5000].map(Duration::from_millis);
    for expected in waits {
        let (reader, wait) = Reader::open(mount).unwrap();
        went_without(mount, Some(folder));
        assert!(wait == expected && servers()[mount].missed.contains(folder), "{wait:?}");
        drop(reader);
        assert!(servers()[mount].missed.is_empty());
    }
}

#[test]
fn a_cached_answer_beside_a_hanging_read_leaves_the_server_silent() {
    let mount = Path::new("/rowreach-cached");
    let (hanging, _) = Reader::open(mount).unwrap();
    went_without(mount, None);
    drop(Reader::open(mount));
    assert_eq!(Reader::open(mount).map(|(_, wait)| wait), Some(SILENT_WAIT));
    drop(hanging);
    assert_ne!(Reader::open(mount).map(|(_, wait)| wait), Some(SILENT_WAIT));
}
