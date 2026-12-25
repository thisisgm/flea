// When a remote folder read ends early the conflicts stay: a source keeps what it read, a target falls back to one check per file.
use super::super::remote_tests::{owned_paths, sshfs_table, AskWatch};
use super::super::{ask_with_mergeable, Question};
use super::*;
use crate::backend::{gvfsroot, merge, testdir::TestDir};
use flea::bytename::ExactText as _;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Instant;

thread_local! {
    static CLOCK: Cell<Option<Clock>> = const { Cell::new(None) };
}

struct Held {
    root: PathBuf,
    wait: Duration,
    row: Duration,
    silent: Option<PathBuf>,
}

static HELD: Mutex<Vec<Held>> = Mutex::new(Vec::new());

pub(super) fn held_clock() -> Option<Clock> {
    CLOCK.with(Cell::get)
}

fn held<T>(dir: &Path, f: impl Fn(&Held) -> T) -> Option<T> {
    let real = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    held.iter().find(|h| h.root == real).map(f)
}

pub(super) fn hold_read(dir: &Path) {
    if let Some((wait, silent)) = held(dir, |h| (h.wait, h.silent.clone())) {
        if let Some(mount) = silent {
            silence(&mount);
        }
        std::thread::sleep(wait);
    }
}

pub(super) fn hold_row(dir: &Path) {
    if let Some(row) = held(dir, |h| h.row) {
        std::thread::sleep(row);
    }
}

// A link to itself in place of the mount: every question that reaches the server fails, and one about a local link still answers.
fn silence(mount: &Path) {
    std::fs::rename(mount, mount.with_extension("gone")).unwrap();
    symlink(mount, mount).unwrap();
}

// Slows reads of one folder, before the first name and at each name, and shortens this thread's limits until dropped.
// A silent mount stops answering when the read starts.
struct Slow(PathBuf);

impl Slow {
    fn on(
        root: &Path,
        (wait, row): (Duration, Duration),
        silent: Option<&Path>,
        clock: (Duration, Duration),
    ) -> Self {
        let (silence, budget) = clock;
        CLOCK.with(|c| c.set(Some(Clock { silence, budget })));
        HELD.lock().unwrap_or_else(|e| e.into_inner()).push(Held {
            root: root.to_path_buf(),
            wait,
            row,
            silent: silent.map(Path::to_path_buf),
        });
        Self(root.to_path_buf())
    }
}

impl Drop for Slow {
    fn drop(&mut self) {
        CLOCK.with(|c| c.set(None));
        HELD.lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|h| h.root != self.0);
    }
}

const SECS: fn(u64) -> Duration = Duration::from_secs;
const MS: fn(u64) -> Duration = Duration::from_millis;
const NONE: Duration = Duration::ZERO;

fn ask(files: &[PathBuf], dst: &Path) -> Question {
    let snap = iomount::mount_snapshot().ok();
    ask_with_mergeable(1, &owned_paths(files), &dst.exact_text(), None, snap).0
}

// A remote source folder "trip" with one name that a local target already holds.
fn merge_pair(d: &TestDir, root: &str) -> (PathBuf, PathBuf, PathBuf) {
    let trip = d.dir(&format!("{root}/trip"));
    d.file(&format!("{root}/trip/a.txt"), "new");
    d.file(&format!("{root}/trip/b.txt"), "new");
    d.dir("local/trip");
    d.file("local/trip/a.txt", "old");
    (d.dir(root), trip, d.dir("local"))
}

fn rels(found: &[merge::Found]) -> Vec<&str> {
    found.iter().map(|f| f.rel.as_str()).collect()
}

#[test]
fn source_folder_keeps_its_conflicts_while_another_read_holds_the_mount() {
    let d = TestDir::new("names-src-busy");
    let (root, trip, local) = merge_pair(&d, "rem");
    let body = sshfs_table(&root);
    let _body = iomount::test_hold_body(body.clone());
    let (started, on_start) = channel();
    let (release, on_release) = channel::<()>();
    let other = {
        let (root, body) = (root.clone(), body.clone());
        std::thread::spawn(move || {
            let mut waited = false;
            let progress = move |_| {
                if !waited {
                    waited = true;
                    let _ = started.send(());
                    let _ = on_release.recv_timeout(SECS(4));
                }
            };
            let _ = searchread::bounded_observed(&root, &body, true, || false, progress);
        })
    };
    on_start.recv_timeout(SECS(5)).unwrap();
    let busy = searchread::bounded_observed(&root, &body, true, || false, |_| {});
    let found = merge::walk(&owned_paths(&[trip]), &local, None);
    release.send(()).unwrap();
    other.join().unwrap();
    assert!(busy.is_err(), "the other read holds the mount");
    assert_eq!(rels(&found), ["a.txt"]);
}

#[test]
fn slow_source_folder_keeps_its_conflicts_while_the_server_answers() {
    let d = TestDir::new("names-src-slow");
    let (root, trip, local) = merge_pair(&d, "rem");
    let _body = iomount::test_hold_body(sshfs_table(&root));
    // Past the silence limit before the first name, and past the target budget between names.
    let _slow = Slow::on(&trip, (MS(2500), MS(300)), None, (SECS(1), MS(100)));
    let found = merge::walk(&owned_paths(&[trip]), &local, None);
    assert_eq!(rels(&found), ["a.txt"]);
    assert!(!Table::read(&root).is_stuck(&root));
}

#[test]
fn silent_source_server_ends_the_walk_and_marks_its_mount() {
    let d = TestDir::new("names-src-silent");
    let (root, trip, local) = merge_pair(&d, "rem");
    let _body = iomount::test_hold_body(sshfs_table(&root));
    let _slow = Slow::on(&trip, (SECS(3), NONE), Some(&root), (MS(500), SECS(1)));
    let at = Instant::now();
    assert!(merge::walk(&owned_paths(&[trip]), &local, None).is_empty());
    assert!(
        at.elapsed() < SECS(3),
        "the walk outlived the silence limit"
    );
    assert!(Table::read(&root).is_stuck(&root));
}

// Pastes five files, one of them already in a remote folder of ten, and answers (stuck, conflicts, per-file checks).
fn slow_target(
    name: &str,
    hold: (Duration, Duration),
    silent: bool,
    clock: (Duration, Duration),
) -> (bool, usize, u64) {
    let d = TestDir::new(name);
    let (dst, _) = (d.dir("remote"), d.dir("src"));
    for i in 4..14 {
        d.file(&format!("remote/f{i}.txt"), "old");
    }
    let files: Vec<_> = (0..5)
        .map(|i| d.file(&format!("src/f{i}.txt"), "x"))
        .collect();
    let _body = iomount::test_hold_body(sshfs_table(&dst));
    let _slow = Slow::on(&dst, hold, silent.then_some(&*dst), clock);
    let watch = AskWatch::on(&dst);
    let q = ask(&files, &dst);
    let (asks, reads) = watch.counts();
    assert_eq!(reads, 1);
    assert!(q.seen.keys().all(|src| *src == files[4]));
    (Table::read(&dst).is_stuck(&dst), q.seen.len(), asks)
}

#[test]
fn target_read_in_one_long_syscall_is_waited_for_while_the_server_answers() {
    let got = slow_target(
        "names-dst-syscall",
        (MS(2500), NONE),
        false,
        (SECS(1), MS(500)),
    );
    assert_eq!(got, (false, 1, 1));
}

#[test]
fn target_read_past_its_budget_checks_per_file_and_leaves_the_mount_usable() {
    let got = slow_target("names-dst-slow", (NONE, MS(150)), false, (SECS(5), MS(300)));
    assert_eq!(got, (false, 1, 5));
}

#[test]
fn silent_target_server_ends_the_question_and_marks_its_mount() {
    let got = slow_target(
        "names-dst-silent",
        (SECS(2), NONE),
        true,
        (MS(500), SECS(1)),
    );
    assert_eq!(got, (true, 0, 0));
}

#[test]
fn silent_server_behind_a_local_link_ends_the_question_and_marks_its_mount() {
    for merging in [false, true] {
        let d = TestDir::new(&format!("names-dst-link-{merging}"));
        let (root, real) = (d.dir("remote"), d.dir("remote/share"));
        let link = d.dir("home").join("nas");
        symlink(&real, &link).unwrap();
        d.dir("src");
        let files: Vec<_> = (0..5)
            .map(|i| d.file(&format!("src/f{i}.txt"), "x"))
            .collect();
        let _body = iomount::test_hold_body(sshfs_table(&root));
        let _slow = Slow::on(&real, (SECS(3), NONE), Some(&root), (MS(500), SECS(1)));
        let (watch, at) = (AskWatch::on(&real), Instant::now());
        let nothing = if merging {
            merge::walk(&owned_paths(&files), &link, None).is_empty()
        } else {
            ask(&files, &link).seen.is_empty()
        };
        assert!(at.elapsed() < SECS(3), "the local link answered for it");
        assert!(nothing && Table::read(&root).is_stuck(&root));
        assert_eq!(watch.counts(), (0, 1), "reads the real folder, not the link");
    }
}

#[test]
fn a_local_link_never_answers_for_the_server_it_points_to() {
    let d = TestDir::new("names-link-gone");
    let (real, link) = (d.dir("remote"), d.dir("home").join("nas"));
    symlink(&real, &link).unwrap();
    assert!(server_answers(&link, None));
    silence(&real);
    assert!(!server_answers(&link, None));
}

#[test]
fn target_read_stops_at_its_row_cap() {
    let d = TestDir::new("names-dst-rows");
    let dst = d.dir("remote");
    for i in 0..4 {
        d.file(&format!("remote/{i}"), "x");
    }
    let table = Table::of(sshfs_table(&dst), &dst);
    assert!(matches!(read_remote_dir(&dst, &table, Some(3)), Ok(None)));
    assert!(matches!(read_remote_dir(&dst, &table, Some(4)), Ok(Some(names)) if names.len() == 4));
    assert!(!table.is_stuck(&dst));
}

// Runs f with a desktop SMB share whose folder list comes from the script.
fn on_share(d: &TestDir, script: &str, f: impl FnOnce(&Path)) {
    let bridge = d.dir("gvfs");
    let share = d.dir("gvfs/smb-share:server=nas,share=data");
    let gio = d.script("fake-gio", &format!("#!/bin/sh\n{script}\n"));
    let body = format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n30 1 0:47 / {} rw - fuse.gvfsd-fuse gvfsd-fuse rw\n",
        bridge.display()
    );
    let _body = iomount::test_hold_body(body);
    gvfslist::set_test_gio_bin(Some(gio.to_string_lossy().into_owned()));
    gvfsroot::with_test_bridge(&bridge.to_string_lossy(), || f(&share));
    gvfslist::set_test_gio_bin(None);
}

const ROW: &str = r"printf 'smb://nas/data/n%s.txt\t4\t(regular)\t\n' $i; i=$((i+1))";

fn share_paste_falls_back(name: &str, script: &str, budget: Duration, within: Duration) {
    let d = TestDir::new(name);
    d.dir("src");
    let files: Vec<_> = (0..3)
        .map(|i| d.file(&format!("src/f{i}.txt"), "x"))
        .collect();
    on_share(&d, script, |share| {
        std::fs::write(share.join("f1.txt"), "old").unwrap();
        let _slow = Slow::on(share, (NONE, NONE), None, (SECS(5), budget));
        let (watch, at) = (AskWatch::on(share), Instant::now());
        let q = ask(&files, share);
        assert_eq!(q.seen.keys().collect::<Vec<_>>(), [&files[1]]);
        assert_eq!(watch.counts(), (3, 1));
        assert!(at.elapsed() < within, "took {:?}", at.elapsed());
        assert!(!Table::read(share).is_stuck(share));
    });
}

#[test]
fn desktop_share_target_stops_at_its_row_cap_and_checks_per_file() {
    let script = format!("i=0; while [ $i -lt 7000 ]; do {ROW}; done; exec sleep 60");
    share_paste_falls_back("names-gvfs-rows", &script, SECS(40), SECS(20));
}

#[test]
fn desktop_share_target_that_keeps_answering_stops_at_its_budget_and_checks_per_file() {
    let script = format!("i=0; while [ $i -lt 100 ]; do {ROW}; sleep 0.1; done");
    share_paste_falls_back(
        "names-gvfs-time",
        &script,
        Duration::from_millis(500),
        SECS(8),
    );
}

#[test]
fn one_unreadable_source_name_keeps_the_other_conflicts() {
    let d = TestDir::new("names-src-partial");
    // The second name is longer than any row can hold, so the read ends partial after the first.
    let script = r"printf 'smb://nas/data/trip/a.txt\t4\t(regular)\t\nsmb://nas/data/trip/%070000d\t4\t(regular)\t\n' 0";
    on_share(&d, script, |share| {
        let trip = share.join("trip");
        std::fs::create_dir(&trip).unwrap();
        std::fs::write(trip.join("a.txt"), "new").unwrap();
        d.dir("local/trip");
        d.file("local/trip/a.txt", "old");
        let table = Table::read(share);
        let read = read_remote_dir(&trip, &table, None).unwrap().unwrap();
        assert!(read.partial.is_some(), "the read is partial");
        let found = merge::walk(&owned_paths(&[trip]), &d.dir("local"), None);
        assert_eq!(rels(&found), ["a.txt"]);
    });
}

#[test]
fn a_failed_check_names_a_path_that_is_not_utf8_exactly() {
    let d = TestDir::new("names-bytes");
    let dst = d.dir("remote");
    let gone = dst.join(OsStr::from_bytes(b"bad_\xff/a"));
    for body in [
        sshfs_table(&dst),
        "1 0 8:1 / / rw - ext4 /dev/a rw\n".into(),
    ] {
        let table = Table::of(body, &dst);
        let stat = table.symlink_metadata_under(&gone, table.dest_remote());
        for path in [
            stat.unwrap_err().path,
            table.canonicalize(&gone).unwrap_err().path,
        ] {
            assert_eq!(flea::bytename::view(&path), gone);
        }
    }
}

#[test]
fn fold_key_joins_every_case_pair_and_drops_characters_servers_ignore() {
    for c in (char::MIN..=char::MAX).filter(|c| !c.is_ascii()) {
        let (lower, upper): (String, String) =
            (c.to_lowercase().collect(), c.to_uppercase().collect());
        if lower.chars().ne([c]) || upper.chars().ne([c]) {
            let key = fold_key(&c.to_string());
            assert_eq!(key, fold_key(&lower), "{c:?} against its lower case");
            assert_eq!(key, fold_key(&upper), "{c:?} against its upper case");
        }
    }
    for (a, b) in [
        ("\u{1e9e}", "ss"),
        ("\u{130}", "i\u{307}"),
        ("\u{130}", "i"),
        ("a\u{fe0f}b\u{200d}", "ab"),
    ] {
        assert_eq!(fold_key(a), fold_key(b), "{a:?} against {b:?}");
    }
}

#[test]
fn short_names_from_windows_and_samba_always_ask() {
    let d = TestDir::new("names-short");
    let dst = d.dir("remote");
    d.file("remote/some long name.txt", "x");
    let table = Table::of(sshfs_table(&dst), &dst);
    let index = read_remote_names(&dst, Some(0), 3, &table)
        .unwrap()
        .unwrap();
    let asks = |name: &str| index.may_contain(OsStr::new(name), &dst.join(name), &table);
    assert!(asks("SOMELO~1.TXT") && asks("FJ2M5T~K.TXT"));
    assert!(!asks("notes.txt~") && !asks("other.txt"));
}
