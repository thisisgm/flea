use super::*;
use crate::backend::{
    gvfslist, iomount,
    searchindex::Index,
    searchread::{bounded_with, gvfs_budget, set_test_gvfs_budget, ReadOptions},
    searchsession::Session,
    searchwalk::WalkProbes,
    searchwalkread::Reader,
    testdir::TestDir,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn gvfs_body(d: &TestDir) -> String {
    format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n30 1 0:45 / {} rw - fuse.gvfsd-fuse gvfsd-fuse rw\n",
        d.join("gvfs").display()
    )
}

fn script(d: &TestDir, name: &str, body: &str) -> String {
    d.script(name, body).to_string_lossy().into_owned()
}

fn open_gvfs(d: &TestDir, root: &Path, fake: &str, timeout: Option<Duration>) -> Session {
    let probes = Arc::new(WalkProbes::new());
    *probes.body.lock().unwrap() = Some(gvfs_body(d));
    *probes.gio_bin.lock().unwrap() = Some(fake.to_string());
    *probes.gio_timeout.lock().unwrap() = timeout;
    let root_str = root.to_str().unwrap();
    let (tx, _) = crate::backend::events::channel();
    Session::open_async_with_probes(root_str, root_str, false, tx, probes)
}

fn wait_pid(pid_file: &Path) -> i32 {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if let Ok(text) = std::fs::read_to_string(pid_file)
            && let Ok(pid) = text.trim().parse::<i32>()
        {
            return pid;
        }
        assert!(Instant::now() < deadline, "gio child never wrote pid");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn assert_pid_dead(pid: impl std::fmt::Display) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Path::new(&format!("/proc/{pid}")).exists() {
        assert!(Instant::now() < deadline, "gio child {pid} stayed alive");
        std::thread::sleep(Duration::from_millis(10));
    }
}

struct PatchGuards(PathBuf);
impl Drop for PatchGuards {
    fn drop(&mut self) {
        set_test_gvfs_budget(None);
        gvfslist::set_test_gio_bin(None);
        iomount::clear_stuck(&self.0);
    }
}

thread_local! {
    pub(super) static DEADLINE_ROWS: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

#[test]
fn bounded_gvfs_uses_call_deadline_and_bounds_hung_and_slow_streams() {
    assert_eq!(gvfs_budget(), iomount::CALL_DEADLINE);
    assert!(gvfs_budget() < gvfslist::GIO_TIMEOUT);

    // 1. Hung server: bounded_with and patch_dir both return within budget as not responding.
    let d1 = TestDir::new("gvfs-bound-hung");
    let root1 = d1.dir("gvfs/dav:host=hung,ssl=false/share");
    let body1 = gvfs_body(&d1);
    let mount1 = iomount::mount_key(&root1, &body1);
    let hung = script(&d1, "hung-gio", "#!/bin/sh\nexec sleep 10\n");
    // The parent knows the PID even when the deadline expires before the script runs.
    let _ = gvfslist::take_test_gio_pid();
    let start = Instant::now();
    let err = bounded_with(
        &root1,
        &body1,
        ReadOptions { follow: true },
        &hung,
        Duration::from_millis(200),
    )
    .err()
    .expect("hung server must return FleaError");
    assert!(start.elapsed() < Duration::from_secs(2), "hung bound exceeded");
    assert!(err.msg.contains("is not responding"), "got {}", err.msg);
    assert_pid_dead(gvfslist::take_test_gio_pid().expect("hung gio was spawned"));
    iomount::clear_stuck(&mount1);

    // End-to-end through Index::patch_dir -> read_bounded -> bounded.
    let _g = PatchGuards(mount1.clone());
    set_test_gvfs_budget(Some(Duration::from_millis(200)));
    gvfslist::set_test_gio_bin(Some(hung));
    let mut index = Index::new();
    let start_patch = Instant::now();
    assert!(!index.patch_dir(&root1, Path::new(""), false, &body1));
    assert!(start_patch.elapsed() < Duration::from_secs(2));
    assert_eq!(index.partial, Some("unreadable"));
    assert_pid_dead(gvfslist::take_test_gio_pid().expect("patch gio was spawned"));
    drop(_g);

    // 2. Slow endless stream: keeps sending every 40 ms so silence timeout never fires,
    //    but the total deadline still kills it and maps to "is not responding".
    let d2 = TestDir::new("gvfs-bound-slow");
    let root2 = d2.dir("gvfs/dav:host=slow,ssl=false/share");
    let body2 = gvfs_body(&d2);
    let mount2 = iomount::mount_key(&root2, &body2);
    let slow = script(
        &d2,
        "slow-gio",
        r#"#!/bin/sh
i=0
while [ "$i" -lt 80 ]; do
  printf 'dav://slow/share/f%d.txt\t1\t(regular)\ttime::modified=10\n' "$i"
  sleep 0.04
  i=$((i + 1))
done
"#,
    );
    DEADLINE_ROWS.set(None);
    let start2 = Instant::now();
    let err2 = bounded_with(
        &root2,
        &body2,
        ReadOptions { follow: true },
        &slow,
        Duration::from_secs(1),
    )
    .err()
    .expect("slow endless stream must trip total deadline");
    assert!(
        start2.elapsed() < Duration::from_secs(2),
        "slow stream ran for {:?} past total bound",
        start2.elapsed()
    );
    assert!(err2.msg.contains("is not responding"), "got {}", err2.msg);
    assert!(DEADLINE_ROWS.take().is_some_and(|rows| rows > 0), "total deadline must cut an active stream");
    assert_pid_dead(gvfslist::take_test_gio_pid().expect("slow gio was spawned"));
    iomount::clear_stuck(&mount2);
}

#[test]
fn gvfs_fallback_matches_folder_listing_for_missing_gio_parse_error_and_phone() {
    let d = TestDir::new("gvfs-search-fallback");
    let share = d.dir("gvfs/dav:host=fb,ssl=false/share");
    d.file("gvfs/dav:host=fb,ssl=false/share/on_disk.txt", "ok");
    d.dir("gvfs/dav:host=fb,ssl=false/share/sub");
    d.file("gvfs/dav:host=fb,ssl=false/share/sub/deep.txt", "ok");
    let phone = d.dir("gvfs/mtp:host=phone/DCIM");
    d.file("gvfs/mtp:host=phone/DCIM/photo.jpg", "ok");
    let body = gvfs_body(&d);

    let missing_gio = d.join("no-such-gio").to_string_lossy().into_owned();
    let garbled = script(&d, "garbled-gio", "#!/bin/sh\necho 'not-a-gvfs-row'\n");
    let failing = script(
        &d,
        "fail-gio",
        "#!/bin/sh\necho 'gio: mtp://phone/DCIM: Operation failed' >&2\nexit 2\n",
    );

    // Missing gio falls back to mounted read in both walk and bounded.
    let mut s1 = open_gvfs(&d, &share, &missing_gio, None);
    s1.join_walk();
    assert_eq!(s1.partial_reason(), None);
    let idx1 = s1.index.lock().unwrap();
    let mut p1: Vec<String> = (0..idx1.len()).map(|r| idx1.path(r)).collect();
    p1.sort();
    assert_eq!(p1, ["on_disk.txt", "sub", "sub/deep.txt"]);

    // Unparseable gio exit 0 falls back to mounted read in both walk and bounded.
    let mut s2 = open_gvfs(&d, &share, &garbled, None);
    s2.join_walk();
    assert_eq!(s2.partial_reason(), None);
    let b2 = bounded_with(&share, &body, ReadOptions { follow: true }, &garbled, Duration::from_secs(2))
        .unwrap()
        .unwrap();
    assert!(b2.visible_entries(false).any(|(n, _)| n == "on_disk.txt"));

    // Phone mount (mtp:) non-timeout gio failure falls back to mounted read.
    let mut s3 = open_gvfs(&d, &phone, &failing, None);
    s3.join_walk();
    assert_eq!(s3.partial_reason(), None);
    let idx3 = s3.index.lock().unwrap();
    let p3: Vec<String> = (0..idx3.len()).map(|r| idx3.path(r)).collect();
    assert_eq!(p3, ["photo.jpg"]);

    // Network mount non-timeout gio failure does NOT fall back to mounted disk files.
    let net_fail = script(
        &d,
        "net-fail-gio",
        "#!/bin/sh\necho 'gio: dav://fb/share: Permission denied' >&2\nexit 2\n",
    );
    let mut s4 = open_gvfs(&d, &share, &net_fail, None);
    s4.join_walk();
    assert_eq!(s4.partial_reason(), Some("unreadable"));
    assert_eq!(s4.indexed(), 0);
}

#[test]
fn gvfs_sibling_aborted_by_mount_refusal_reports_error_not_cancelled() {
    let d = TestDir::new("gvfs-sibling-refused");
    let sub_a = d.dir("gvfs/dav:host=race,ssl=false/share/sub_a");
    let sub_b = d.dir("gvfs/dav:host=race,ssl=false/share/sub_b");
    let body = gvfs_body(&d);
    let mount = iomount::mount_key(&sub_a, &body);
    let started = d.join("b.started");
    let pid_b = d.join("b.pid");
    let fake = script(
        &d,
        "race-gio",
        &format!(
            r#"#!/bin/sh
dir="$7"
case "$dir" in
  */sub_b)
    echo $$ > "{pid_b}"
    printf 'dav://race/share/sub_b/partial.txt\t1\t(regular)\ttime::modified=10\n'
    touch "{started}"
    exec sleep 60 ;;
  *)
    exec sleep 60 ;;
esac
"#,
            pid_b = pid_b.display(),
            started = started.display(),
        ),
    );
    let reader = Reader::new(&body);
    let probes_b = WalkProbes::new();
    *probes_b.gio_bin.lock().unwrap() = Some(fake.clone());
    *probes_b.gio_timeout.lock().unwrap() = Some(Duration::from_secs(5));

    let probes_a = WalkProbes::new();
    *probes_a.gio_bin.lock().unwrap() = Some(fake);
    *probes_a.gio_timeout.lock().unwrap() = Some(Duration::from_millis(80));

    let (child_pid, err_b) = std::thread::scope(|scope| {
        let handle_b = scope.spawn(|| reader.read(&sub_b, false, false, &probes_b));

        let wait = Instant::now() + Duration::from_secs(3);
        while !started.exists() {
            assert!(Instant::now() < wait, "sibling worker never entered read_gvfs");
            std::thread::sleep(Duration::from_millis(10));
        }
        let child_pid = wait_pid(&pid_b);

        // Timeout on sub_a flips refused=true while user cancel remains false.
        let err_a = reader
            .read(&sub_a, false, false, &probes_a)
            .err()
            .expect("sub_a must time out");
        assert_eq!(err_a.kind(), ErrorKind::TimedOut);

        // Sibling sub_b was aborted by mount refusal, so it must return Err, never Ok(cancelled).
        let err_b = handle_b
            .join()
            .unwrap()
            .err()
            .expect("sibling stopped by mount refusal must not return Ok(cancelled)");
        (child_pid, err_b)
    });
    assert!(
        err_b.to_string().contains("did not answer"),
        "unexpected sibling error: {err_b}"
    );
    assert_pid_dead(child_pid);
    iomount::clear_stuck(&mount);
}

#[test]
fn gvfs_read_rejects_percent_encoded_slash_nul_and_dot_entries() {
    let d = TestDir::new("gvfs-bad-names");
    let root = d.dir("gvfs/dav:host=names,ssl=false/share");
    let body = gvfs_body(&d);
    let calls = d.join("calls.log");
    let fake = script(
        &d,
        "bad-names-gio",
        &format!(
            r#"#!/bin/sh
printf '%s\n' "$7" >> "{calls}"
printf 'dav://names/share/..%%2F..%%2Fetc\t0\t(directory)\ttime::modified=10\n'
printf 'dav://names/share/a%%2Fb.txt\t4\t(regular)\ttime::modified=10\n'
printf 'dav://names/share/bad%%00name.txt\t4\t(regular)\ttime::modified=10\n'
printf 'dav://names/share/.\t0\t(directory)\ttime::modified=10\n'
printf 'dav://names/share/..\t0\t(directory)\ttime::modified=10\n'
printf 'dav://names/share/good.txt\t7\t(regular)\ttime::modified=10\n'
"#,
            calls = calls.display(),
        ),
    );
    let dir = match read_gvfs_deadline(&root, &body, &fake, Duration::from_secs(5), None, || false) {
        GvfsRead::Done(dir) => dir,
        _ => panic!("expected Done"),
    };
    let names: Vec<Vec<u8>> = dir
        .visible_entries(true)
        .map(|(name, _)| name.as_bytes().to_vec())
        .collect();
    assert_eq!(names, vec![b"good.txt".to_vec()]);

    let _ = std::fs::remove_file(&calls);
    let mut session = open_gvfs(&d, &root, &fake, None);
    session.join_walk();
    assert_eq!(std::fs::read_to_string(&calls).unwrap().lines().count(), 1);
    let idx = session.index.lock().unwrap();
    let paths: Vec<String> = (0..idx.len()).map(|r| idx.path(r)).collect();
    assert_eq!(paths, ["good.txt"]);
}

#[test]
fn gvfs_error_classification_ignores_target_folder_named_not_found() {
    let d = TestDir::new("gvfs-not-found-name");
    let share = d.dir("gvfs/dav:host=nf,ssl=false/share");
    let nf_dir = d.dir("gvfs/dav:host=nf,ssl=false/share/Not Found");
    let nd_dir = d.dir("gvfs/dav:host=nf,ssl=false/share/Not a directory");
    let body = gvfs_body(&d);

    let path_denied = script(
        &d,
        "path-denied",
        &format!(
            "#!/bin/sh\necho 'gio: {}: Permission denied' >&2\nexit 2\n",
            nf_dir.display()
        ),
    );
    let uri_denied = script(
        &d,
        "uri-denied",
        "#!/bin/sh\necho 'gio: smb://nf/share/Not Found: Permission denied' >&2\nexit 2\n",
    );
    let nd_denied = script(
        &d,
        "nd-denied",
        "#!/bin/sh\necho 'gio: smb://nf/share/Not a directory: Permission denied' >&2\nexit 2\n",
    );
    for (dir, gio) in [(&nf_dir, &path_denied), (&nf_dir, &uri_denied), (&nd_dir, &nd_denied)] {
        match read_gvfs_deadline(dir, &body, gio, Duration::from_secs(5), None, || false) {
            GvfsRead::Failed(err) => assert_eq!(err.raw_os_error(), None, "must not spoof ENOENT/ENOTDIR: {err}"),
            _ => panic!("expected Failed"),
        }
    }

    // Real Not Found and Not a directory still map to ENOENT (2) and ENOTDIR (20).
    let real_nf = script(
        &d,
        "real-nf",
        "#!/bin/sh\necho 'gio: davs://nf/share/gone: HTTP Error: Not Found' >&2\nexit 2\n",
    );
    let real_nd = script(
        &d,
        "real-nd",
        "#!/bin/sh\necho 'gio: smb://nf/share/file: Not a directory' >&2\nexit 2\n",
    );
    match read_gvfs_deadline(&share.join("gone"), &body, &real_nf, Duration::from_secs(5), None, || false) {
        GvfsRead::Failed(err) => assert_eq!(err.raw_os_error(), Some(2)),
        _ => panic!("expected Failed(ENOENT)"),
    }
    match read_gvfs_deadline(&share.join("file"), &body, &real_nd, Duration::from_secs(5), None, || false) {
        GvfsRead::Failed(err) => assert_eq!(err.raw_os_error(), Some(20)),
        _ => panic!("expected Failed(ENOTDIR)"),
    }

    // Patching a denied folder literally named "Not Found" preserves its subtree and marks unreadable.
    let mut index = Index::new();
    let initial = script(
        &d,
        "init-gio",
        r#"#!/bin/sh
case "$7" in
  */share) printf 'dav://nf/share/Not%%20Found\t0\t(directory)\ttime::modified=10\n' ;;
  *) printf 'dav://nf/share/Not%%20Found/keep.txt\t5\t(regular)\ttime::modified=10\n' ;;
esac
"#,
    );
    let root_read = read_gvfs(&share, &body, &initial, Duration::from_secs(5), || false).unwrap();
    let child_read = read_gvfs(&nf_dir, &body, &initial, Duration::from_secs(5), || false).unwrap();
    assert!(index.push_directory_read(OsStr::new(""), &root_read, false));
    assert!(index.push_directory_read(OsStr::new("Not Found"), &child_read, false));
    let _g = PatchGuards(iomount::mount_key(&share, &body));
    gvfslist::set_test_gio_bin(Some(uri_denied));
    assert!(!index.patch_dir(&share, Path::new("Not Found"), false, &body));
    assert_eq!(index.partial, Some("unreadable"));
    let mut paths: Vec<String> = (0..index.len()).map(|r| index.path(r)).collect();
    paths.sort();
    assert_eq!(paths, ["Not Found", "Not Found/keep.txt"]);
}
