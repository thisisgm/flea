use super::*;
use crate::backend::events::channel;
use crate::backend::gitfixture::Fixture;
use crate::backend::inotifyburst::event;
use crate::json::field_str;
use std::path::Path;

// Bounds the wait for a kernel event; the test asserts what arrived, never how long it took.
const EVENT_WAIT: Duration = Duration::from_secs(10);

fn changed(rx: &std::sync::mpsc::Receiver<Event>, wait: Duration) -> Option<String> {
    match rx.recv_timeout(wait) {
        Ok(Event::Git(line)) => Some(line),
        Ok(_) => panic!("not a Git line"),
        Err(_) => None,
    }
}

// Sample input: a rename over index, a branch ref and a lock, each a real inotify record.
#[test]
fn a_rename_over_index_counts_and_a_lock_or_a_dropped_descriptor_does_not() {
    let counts = |records: &[(i32, u32, &[u8])], wds: &[i32]| {
        let burst = records
            .iter()
            .flat_map(|(wd, mask, name)| event(*wd, *mask, name))
            .collect::<Vec<u8>>();
        let mut shared = Shared {
            wds: wds.to_vec(),
            ..Shared::default()
        };
        record_changes(&burst, &mut shared)
    };
    assert!(counts(&[(3, IN_MOVED_TO, b"index\0\0\0")], &[3]));
    assert!(counts(&[(4, IN_DELETE, b"feature\0")], &[3, 4]));
    assert!(counts(&[(4, IN_CREATE | IN_ISDIR, b"feature\0")], &[4]));
    assert!(!counts(&[(4, IN_CREATE, b"feature\0")], &[4]));
    assert!(!counts(&[(3, IN_MOVED_TO, b"index.lock\0\0")], &[3]));
    assert!(!counts(&[(3, IN_DELETE, b"HEAD.lock\0\0\0")], &[3]));
    assert!(
        !counts(&[(9, IN_MOVED_TO, b"index\0\0\0")], &[3]),
        "a descriptor no longer held"
    );
    assert!(
        counts(&[(3, IN_IGNORED, b"")], &[3]),
        "the metadata folder itself went"
    );
    assert!(
        counts(&[(-1, IN_Q_OVERFLOW, b"")], &[3]),
        "a full queue may have dropped the rename"
    );
}

#[test]
fn a_burst_waits_to_settle_never_past_its_cap_and_never_inside_the_gap() {
    let first = Instant::now();
    assert_eq!(due(first, first, None), first + QUIET);
    let late = first + Duration::from_millis(900);
    assert_eq!(
        due(first, late, None),
        first + CAP,
        "a repository written without pause still answers"
    );
    let last = first - Duration::from_millis(200);
    assert_eq!(
        due(first, first, Some(last)),
        last + GAP,
        "two lines are never closer than the gap"
    );
}

unsafe extern "C" {
    fn pipe(fds: *mut c_int) -> c_int;
    fn write(fd: c_int, buf: *const std::ffi::c_void, count: usize) -> isize;
    fn close(fd: c_int) -> c_int;
}

// The pump reads any descriptor, so bursts through a pipe stand for the kernel's; the pipe closing ends it.
fn lines_for(records: &[(i32, u32, &[u8])]) -> Vec<String> {
    let mut ends = [0 as c_int; 2];
    assert_eq!(unsafe { pipe(ends.as_mut_ptr()) }, 0);
    let bytes: Vec<u8> = records
        .iter()
        .flat_map(|(wd, mask, name)| event(*wd, *mask, name))
        .collect();
    assert_eq!(
        unsafe { write(ends[1], bytes.as_ptr().cast(), bytes.len()) },
        bytes.len() as isize
    );
    unsafe { close(ends[1]) };
    let (tx, rx) = channel();
    let shared = Mutex::new(Shared {
        wds: vec![3, 4],
        path: "/repo/src".into(),
        ..Shared::default()
    });
    pump(ends[0], crate::backend::peekpump::SKIPPED, &shared, &tx);
    unsafe { close(ends[0]) };
    rx.try_iter()
        .map(|event| match event {
            Event::Git(line) => line,
            _ => panic!("not a Git line"),
        })
        .collect()
}

#[test]
fn one_git_command_is_one_line_naming_the_shown_folder() {
    let commit: &[(i32, u32, &[u8])] = &[
        (3, IN_MOVED_TO, b"index\0\0\0"),
        (4, IN_MOVED_TO, b"main\0\0\0\0"),
        (3, IN_MOVED_TO, b"ORIG_HEAD\0\0\0"),
    ];
    let lines = lines_for(commit);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(field_str(&lines[0], "t").as_deref(), Some("gitchanged"));
    assert_eq!(field_str(&lines[0], "path").as_deref(), Some("/repo/src"));
    assert!(
        lines_for(&[(3, IN_MOVED_TO, b"index.lock\0\0")]).is_empty(),
        "a shell prompt's own lock is nothing"
    );
}

#[test]
fn a_folder_outside_a_repository_starts_no_thread_and_watches_nothing() {
    let (tx, _rx) = channel();
    let mut watch = RepoWatch::new(tx);
    watch.follow(Vec::new(), "/not/a/repository");
    assert!(watch.pump.is_none() && watch.watched().is_empty());
    let d = Fixture::new();
    d.write(".git/HEAD", b"ref: refs/heads/main\n");
    let repo = crate::backend::gitprobe::discover(&d.0).unwrap().unwrap();
    watch.follow(repo.metadata_dirs(), d.0.to_str().unwrap());
    assert!(watch.pump.is_some() && !watch.watched().is_empty());
    watch.follow(Vec::new(), "/not/a/repository");
    assert!(watch.pump.is_none() && watch.watched().is_empty());
}

#[test]
fn the_same_repository_renames_its_line_for_a_new_folder() {
    let (tx, rx) = channel();
    let mut watch = RepoWatch::new(tx);
    let d = Fixture::new();
    d.write(".git/HEAD", b"ref: refs/heads/main\n");
    d.write(".git/index", b"old index\n");
    let dirs = vec![d.path(".git")];
    let subfolder = d.path("src");
    std::fs::create_dir(&subfolder).unwrap();
    let shown = subfolder.to_str().unwrap();
    watch.follow(dirs.clone(), d.0.to_str().unwrap());
    watch.follow(dirs, shown);
    while changed(&rx, GAP + QUIET).is_some() {}

    d.write(".git/index.lock", b"new index\n");
    std::fs::rename(d.path(".git/index.lock"), d.path(".git/index")).unwrap();
    let line = changed(&rx, EVENT_WAIT).expect("the index rename answers a line");
    assert_eq!(field_str(&line, "path").as_deref(), Some(shown));
}

#[test]
fn a_watch_that_could_not_arm_retries_on_the_next_status() {
    let (tx, _rx) = channel();
    let mut watch = RepoWatch::new(tx);
    let d = Fixture::new();
    let dirs = vec![d.path(".git")];
    let shown = d.0.to_str().unwrap();
    watch.follow(dirs.clone(), shown);
    assert!(watch.watched().is_empty());
    d.write(".git/HEAD", b"ref: refs/heads/main\n");
    watch.follow(dirs.clone(), shown);
    assert_eq!(watch.watched(), dirs);
}

#[test]
fn a_partly_armed_watch_retries_the_missing_directory_on_the_next_status() {
    let (tx, rx) = channel();
    let mut watch = RepoWatch::new(tx);
    let d = Fixture::new();
    d.write(".git/HEAD", b"ref: refs/heads/main\n");
    let dirs = vec![d.path(".git"), d.path(".git/refs/heads")];
    let shown = d.0.to_str().unwrap();
    watch.follow(dirs.clone(), shown);
    d.write(".git/refs/heads/main.lock", b"ref\n");
    while changed(&rx, GAP + QUIET).is_some() {}
    watch.follow(dirs, shown);
    std::fs::rename(
        d.path(".git/refs/heads/main.lock"),
        d.path(".git/refs/heads/main"),
    )
    .unwrap();
    assert!(
        changed(&rx, EVENT_WAIT).is_some(),
        "the retried directory answers a line"
    );
}

#[test]
fn a_recreated_ref_directory_arms_again_at_the_same_path() {
    let (tx, rx) = channel();
    let mut watch = RepoWatch::new(tx);
    let d = Fixture::new();
    d.write(".git/refs/heads/feature/old", b"ref\n");
    let directory = d.path(".git/refs/heads/feature");
    let dirs = vec![d.path(".git"), directory.clone()];
    let shown = d.0.to_str().unwrap();
    watch.follow(dirs.clone(), shown);

    std::fs::remove_file(d.path(".git/refs/heads/feature/old")).unwrap();
    std::fs::remove_dir(directory).unwrap();
    d.write(".git/refs/heads/feature/new.lock", b"ref\n");
    assert!(changed(&rx, EVENT_WAIT).is_some());
    while changed(&rx, GAP + QUIET).is_some() {}
    watch.follow(dirs, shown);
    std::fs::rename(
        d.path(".git/refs/heads/feature/new.lock"),
        d.path(".git/refs/heads/feature/new"),
    )
    .unwrap();
    assert!(
        changed(&rx, EVENT_WAIT).is_some(),
        "the recreated directory answers a line"
    );
}

#[test]
fn an_overflow_rearms_the_same_directory_list() {
    let (tx, rx) = channel();
    let mut watch = RepoWatch::new(tx);
    let d = Fixture::new();
    d.write(".git/HEAD", b"ref: refs/heads/main\n");
    let dirs = vec![d.path(".git")];
    let shown = d.0.to_str().unwrap();
    watch.follow(dirs.clone(), shown);
    assert_eq!(watch.watched(), dirs);
    {
        let mut shared = watch.shared.lock().unwrap();
        // Stand in for a dead descriptor whose IN_IGNORED event was lost.
        shared.wds[0] = -1;
        assert!(record_changes(&event(-1, IN_Q_OVERFLOW, b""), &mut shared));
        assert!(shared.overflowed);
    }
    watch.follow(dirs.clone(), shown);
    assert!(
        !watch.shared.lock().unwrap().overflowed,
        "overflow forces rearming even when the requested paths match"
    );
    assert_eq!(watch.watched(), dirs);
    d.write(".git/index.lock", b"staged\n");
    std::fs::rename(d.path(".git/index.lock"), d.path(".git/index")).unwrap();
    assert!(
        changed(&rx, EVENT_WAIT).is_some(),
        "the rearmed directory answers a line"
    );
}

fn watched_names(watch: &RepoWatch, root: &Path) -> Vec<String> {
    watch
        .watched()
        .iter()
        .map(|dir| {
            dir.strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect()
}

#[test]
fn real_commit_and_checkout_each_answer_and_a_slashed_branch_folder_is_watched() {
    if !Fixture::available() {
        return;
    }
    let d = Fixture::new();
    d.repo();
    d.write("a.txt", b"one\n");
    d.git(&["add", "-A"]);
    d.git(&["commit", "-q", "-m", "first"]);
    let root = d.0.canonicalize().unwrap();
    let repo = crate::backend::gitprobe::discover(&root).unwrap().unwrap();
    let (tx, rx) = channel();
    let mut watch = RepoWatch::new(tx);
    let shown = root.to_string_lossy().into_owned();
    watch.follow(repo.metadata_dirs(), &shown);
    assert_eq!(watched_names(&watch, &root), [".git", ".git/refs/heads"]);
    d.write("a.txt", b"two\n");
    d.git(&["commit", "-q", "-a", "-m", "second"]);
    assert!(
        changed(&rx, EVENT_WAIT).is_some(),
        "a commit from a terminal answers a line"
    );
    d.git(&["checkout", "-q", "-b", "feature/login"]);
    assert!(
        changed(&rx, EVENT_WAIT).is_some(),
        "a checkout answers a line"
    );
    watch.follow(repo.metadata_dirs(), &shown);
    // Drain any line still owed by the checkout before moving only the branch ref.
    while changed(&rx, GAP + QUIET).is_some() {}
    d.git(&["update-ref", "refs/heads/feature/login", "HEAD~1"]);
    assert!(
        changed(&rx, EVENT_WAIT).is_some(),
        "moving a slashed branch ref answers a line"
    );
    assert_eq!(
        watched_names(&watch, &root),
        [".git", ".git/refs/heads", ".git/refs/heads/feature"]
    );
    d.write("a.txt", b"four\n");
    d.git(&["stash", "-q"]);
    assert!(changed(&rx, EVENT_WAIT).is_some(), "a stash answers a line");
}

#[test]
fn an_orphan_branch_first_commit_arms_its_new_ref_directory() {
    if !Fixture::available() {
        return;
    }
    let d = Fixture::new();
    d.repo();
    d.write("a.txt", b"one\n");
    d.git(&["add", "-A"]);
    d.git(&["commit", "-q", "-m", "first"]);
    d.git(&["branch", "feature/other"]);
    d.git(&["checkout", "-q", "--orphan", "feature/area/login"]);

    let root = d.0.canonicalize().unwrap();
    let shown = root.to_str().unwrap();
    let parent = root.join(".git/refs/heads/feature/area");
    let repo = crate::backend::gitprobe::discover(&root).unwrap().unwrap();
    let before = repo.metadata_dirs();
    assert!(!parent.exists());
    assert!(before.contains(&root.join(".git/refs/heads/feature")));
    let (tx, rx) = channel();
    let mut watch = RepoWatch::new(tx);
    watch.follow(before, shown);

    d.git(&["commit", "-q", "-m", "orphan first"]);
    assert!(
        changed(&rx, EVENT_WAIT).is_some(),
        "the first commit signals a refresh"
    );
    watch.follow(repo.metadata_dirs(), shown);
    assert!(watch.watched().contains(&parent));

    d.write("a.txt", b"two\n");
    d.git(&["commit", "-q", "-a", "-m", "orphan second"]);
    assert!(changed(&rx, EVENT_WAIT).is_some());
    while changed(&rx, GAP + QUIET).is_some() {}
    d.git(&["update-ref", "refs/heads/feature/area/login", "HEAD~1"]);
    assert!(
        changed(&rx, EVENT_WAIT).is_some(),
        "the ref-only move signals a refresh"
    );
}

#[test]
fn freshness_never_sees_a_drained_burst_before_changes_updates() {
    let mut ends = [0 as c_int; 2];
    // SAFETY: ends is a valid 2-element c_int array for pipe(2).
    assert_eq!(unsafe { pipe(ends.as_mut_ptr()) }, 0);
    let bytes = event(3, IN_MOVED_TO, b"index\0\0\0");
    // SAFETY: ends[1] is an open pipe write end and bytes is valid for bytes.len().
    assert_eq!(
        unsafe { write(ends[1], bytes.as_ptr().cast(), bytes.len()) },
        bytes.len() as isize
    );
    let shared = Arc::new(Mutex::new(Shared {
        wds: vec![3],
        path: "/repo".into(),
        ..Shared::default()
    }));
    let guard = shared.lock().unwrap();
    let worker_shared = Arc::clone(&shared);
    let read_fd = ends[0];
    let handle = std::thread::spawn(move || {
        let mut buf = [0u8; BUF];
        drain_and_record(read_fd, &mut buf, &worker_shared)
    });
    // While shared is held by the freshness check, drain_and_record cannot drain the fd.
    std::thread::sleep(Duration::from_millis(20));
    assert!(wake::wait(&mut [wake::watch(ends[0])], 0));
    assert_eq!(guard.changes, 0);
    drop(guard);
    assert_eq!(handle.join().unwrap(), Some(true));
    // Once drained, shared.changes is already updated under the same lock.
    let after = shared.lock().unwrap();
    assert!(!wake::wait(&mut [wake::watch(ends[0])], 0));
    assert_eq!(after.changes, 1);
    drop(after);
    // SAFETY: both ends are open fds owned by this test and no worker thread uses them now.
    unsafe {
        close(ends[0]);
        close(ends[1]);
    }
}
