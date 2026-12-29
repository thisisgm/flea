// A server under a local folder: the same rows while it answers, one short wait and a capped number of readers when it does not.
use super::*;
use crate::backend::contentsreq::away::stat_local_window;
use super::reader::{servers, SILENT_WAIT};
use super::slots::{went_without, Reader};
pub(super) use super::reader::wait_for_readers as returned;
use crate::backend::events::{channel, Event};
use crate::backend::iomount::CALL_DEADLINE;
use crate::backend::iomount::{test_hold_body, STUCK_TTL};
use crate::backend::meta::{stat_all, stat_all_btime, stat_range};
use crate::backend::testdir::TestDir;
use flea::ui_logic_file_search::ContentsMatch;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

pub(super) fn with_server(mount: &Path) -> String {
    let disk = "1 0 8:1 / / rw - ext4 /dev/a rw";
    format!("{disk}\n30 1 0:45 / {} rw - fuse.sshfs h:/ rw\n", mount.display())
}

pub(super) fn asked(mount: &Path) -> bool {
    servers().contains_key(mount)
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
fn a_search_does_not_follow_a_servers_link_into_another_server() {
    let d = TestDir::new("rowreach-cross");
    let share = d.dir("share");
    std::os::unix::fs::symlink(d.path(), share.join("away")).unwrap();
    let mut l = Listing::new();
    l.push_entry("share/away", false, true);
    let _body = test_hold_body(with_server(&share));
    let link = |l: &Listing| {
        let row = &stat_range(d.path(), l, 0, 1).0[0];
        (row.mode & crate::backend::meta::S_IFMT, row.target_is_dir)
    };
    assert_eq!(link(&l), (crate::backend::meta::S_IFLNK, true));
    l.search_links = true;
    assert_eq!(link(&l), (crate::backend::meta::S_IFLNK, false), "its target is left to the search");
    assert!(asked(&share));
}

#[test]
fn flat_rows_match_mount_leaves_only_under_their_own_parent() {
    let d = TestDir::new("rowreach-flat-parents");
    let base = d.dir("local");
    let other = d.dir("other");
    let share = d.dir("local/share");
    let unrelated = d.dir("other/share");
    let alias = d.path().join("alias");
    std::os::unix::fs::symlink(&base, &alias).unwrap();
    let mut rows = Listing::new();
    rows.push("share", true);

    let _body = test_hold_body(with_server(&unrelated));
    let table = mounts().unwrap();
    use crate::backend::mountinfo::{test_link_reads, test_reset_link_reads};
    test_reset_link_reads();
    assert_eq!(table.resolve_path(&alias).as_ref(), base.as_path());
    let once = test_link_reads();
    assert!(!once.is_empty());
    test_reset_link_reads();
    let reach = Reach::of(&alias, &rows, 0..1).unwrap();
    assert!(reach.away.is_empty());
    assert_eq!(test_link_reads(), once);

    let body = format!(
        "{}31 1 0:46 / {} rw - nfs4 h:/ rw\n",
        with_server(&unrelated),
        share.display()
    );
    let _body = test_hold_body(body);
    for (parent, mount) in [(&alias, &share), (&other, &unrelated)] {
        let reach = Reach::of(parent, &rows, 0..1).unwrap();
        assert_eq!(reach.away.get("share"), Some(mount));
    }
}

#[test]
fn a_partial_viewport_matches_a_non_utf8_leaf_with_a_slash_outside_it() {
    use std::os::unix::ffi::OsStrExt;

    let d = TestDir::new("rowreach-flat-bytes");
    let leaf = std::ffi::OsStr::from_bytes(b"share-\xff");
    let mount = d.path().join(leaf);
    std::fs::write(&mount, "remote").unwrap();
    let _body = test_hold_body(with_server(&d.path().join(r"share-\377")));
    let mut rows = Listing::new();
    rows.push("outside/range", false);
    rows.push(&leaf.exact_text(), false);
    let reach = Reach::of(d.path(), &rows, 1..2).unwrap();
    assert_eq!(reach.away.len(), 1);
    assert_eq!(reach.away.get(rows.name(1)), Some(&mount));
    assert_eq!(stat_range(d.path(), &rows, 1, 1).0[0].size, 6);
    assert!(asked(&mount));
}

#[test]
fn hits_of_a_content_search_pass_a_silent_server() {
    let d = TestDir::new("rowreach-contents");
    let share = d.dir("share");
    let mut l = Listing::new();
    let mut hits = Vec::new();
    for (row, path) in ["share/hit.txt", "hit.txt"].into_iter().enumerate() {
        d.file(path, "needle");
        l.push(path, false);
        let (path, path_bytes, line) = (path.into(), path.into(), "needle".into());
        hits.push(ContentsMatch { row, path, path_bytes, line_no: 1, line, operable: true });
    }
    let _body = test_hold_body(with_server(&share));
    let sizes = || stat_local_window(d.path(), &l, &hits, 0, 2).0.iter().map(|m| m.size).collect::<Vec<_>>();
    assert_eq!(sizes(), [6, 6]);
    let hanging = [Reader::open(&share, || None).unwrap(), Reader::open(&share, || None).unwrap()];
    went_without(&share);
    assert_eq!(sizes(), [0, 6], "only the hit on the silent server goes without");
    drop(hanging);
    assert_eq!(sizes(), [6, 6]);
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
    super::reader::TEST_NOTICES.with_borrow_mut(|slot| *slot = Some(events));
    let d = TestDir::new("rowreach-silent");
    let (mount, folder) = (d.dir("share"), d.path());
    let (reads, (release, held)) = (Arc::new(AtomicUsize::new(0)), mpsc::channel::<()>());
    let held = Arc::new(Mutex::new(held));
    let recovery = Arc::default();
    let ask = || {
        let (reads, held) = (Arc::clone(&reads), Arc::clone(&held));
        let jobs = vec![(mount.clone(), ())];
        read_default(folder, Some(&recovery), jobs, move |_, (), _| {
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
    let named = |event: Event| matches!(event, Event::RowsRecovered(notice) if notice.claim(Some(&recovery)));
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
        read_default(Path::new("/"), None, jobs, |_, late, _| {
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
    let recovery = Arc::default();
    let ask = |fails_after: Duration| {
        let jobs = vec![(mount.clone(), fails_after)];
        let mount = mount.clone();
        read_default(d.path(), Some(&recovery), jobs, move |_, after, _| {
            std::thread::sleep(*after);
            mount.is_dir()
        })
    };
    assert_eq!(ask(FIRST_WAIT + Duration::from_millis(50)), [None]);
    returned(&mount);
    assert!(servers()[&mount].silent, "the folder still waits for the server");
    assert_eq!(ask(SILENT_WAIT * 3), [None], "a dead server gets the short wait, not the doubled one");
    returned(&mount);
    // It answers again.
    std::fs::create_dir(&mount).unwrap();
    assert_eq!(ask(Duration::ZERO), [Some(true)]);
    assert!(!servers()[&mount].silent);
}

#[test]
fn a_late_pass_is_judged_by_every_row_it_left_out() {
    let mount = Path::new("/rowreach-every");
    let asked = Arc::new(Mutex::new([0, 0]));
    let counts = Arc::clone(&asked);
    let jobs = vec![(mount.to_path_buf(), 0), (mount.to_path_buf(), 1)];
    let read = read_default(Path::new("/"), None, jobs, move |_, row: &usize, _| {
        counts.lock().unwrap()[*row] += 1;
        // Only the second row is late, so the first one alone would speak for a server that misses again.
        std::thread::sleep(FIRST_WAIT * 2 * *row as u32);
    });
    assert_eq!(read, [None, None]);
    returned(mount);
    assert_eq!(*asked.lock().unwrap(), [2, 2]);
}

#[test]
fn an_idle_automount_is_a_server_and_a_disk_mounted_by_one_is_not() {
    let d = TestDir::new("rowreach-auto");
    let auto = d.dir("auto");
    let mut l = Listing::new();
    l.push_entry("to-auto", false, true);
    let leads = |body: String| {
        let _body = test_hold_body(body);
        Reach::of(d.path(), &l, 0..1).is_some_and(|reach| reach.leads_away("to-auto", "auto/docs"))
    };
    let idle = with_server(&auto).replace("fuse.sshfs", "autofs");
    assert!(leads(idle.clone()));
    assert!(leads(format!("{idle}31 30 0:46 / {} rw - nfs4 h:/ rw\n", auto.display())));
    assert!(!leads(format!("{idle}31 30 8:2 / {} rw - vfat /dev/b rw\n", auto.display())));
    assert!(!leads(with_server(Path::new("/proc/sys/fs/binfmt_misc")).replace("fuse.sshfs", "autofs")));
}

#[test]
fn a_cached_answer_beside_a_hanging_read_leaves_the_server_silent() {
    let mount = Path::new("/rowreach-cached");
    let (hanging, _) = Reader::open(mount, || None).unwrap();
    went_without(mount);
    drop(Reader::open(mount, || None));
    assert_eq!(Reader::open(mount, || None).map(|(_, wait)| wait), Some(SILENT_WAIT));
    drop(hanging);
    assert_eq!(Reader::open(mount, || None).map(|(_, wait)| wait), Some(SILENT_WAIT));
}

fn read_default<J: std::fmt::Debug + Send + Sync + 'static, T: Clone + Default + PartialEq + Send + Sync + 'static>(
    base: &Path,
    recovery: Option<&Arc<Recovery>>,
    jobs: Vec<(PathBuf, J)>,
    one: impl Fn(&StatDirectory<'_>, &J, &mut NameBuffer) -> T + Send + Sync + 'static,
) -> Vec<Option<T>> {
    read(base, recovery, false, jobs.into_iter().map(|(mount, job)| (mount, job, T::default())).collect(), one, |job| base.join(format!("{job:?}")))
}
