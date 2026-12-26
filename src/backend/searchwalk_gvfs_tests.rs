use super::*;
use crate::backend::{iomount, testdir::TestDir};
use std::time::Duration;

fn gvfs_body(d: &TestDir) -> String {
    format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n30 1 0:45 / {} rw - fuse.gvfsd-fuse gvfsd-fuse rw\n",
        d.join("gvfs").display()
    )
}

fn share_dir(d: &TestDir) -> PathBuf {
    d.dir("gvfs/dav:host=test,ssl=false/share")
}

fn script(d: &TestDir, name: &str, body: &str) -> String {
    d.script(name, body).to_string_lossy().into_owned()
}

fn open_gvfs(
    d: &TestDir,
    root: &Path,
    fake: &str,
    hidden: bool,
    timeout: Option<Duration>,
) -> Session {
    let probes = Arc::new(WalkProbes::new());
    *probes.body.lock().unwrap() = Some(gvfs_body(d));
    *probes.gio_bin.lock().unwrap() = Some(fake.to_string());
    *probes.gio_timeout.lock().unwrap() = timeout;
    let root_str = root.to_str().unwrap();
    let (tx, _) = crate::backend::events::channel();
    Session::open_async_with_probes(root_str, root_str, hidden, tx, probes)
}

#[test]
fn gvfs_walk_uses_gio_preserves_hidden_dot_hidden_raw_bytes_and_skips_links() {
    let d = TestDir::new("gvfs-search-gio");
    let root = share_dir(&d);
    // Decoy file on disk proves getdents64 was never used.
    d.file("gvfs/dav:host=test,ssl=false/share/from_fuse_disk.txt", "");
    std::fs::write(
        d.join("gvfs/dav:host=test,ssl=false/share/.hidden"),
        b"secret.txt\nraw-\xff\n",
    )
    .unwrap();
    let log = d.join("gio_calls.log");
    let fake = script(
        &d,
        "fake-gio",
        &format!(
            r#"#!/bin/sh
dir="$7"
printf '%s\n' "$dir" >> "{log}"
case "$dir" in
  */share)
    printf 'dav://test/share/.hidden\t18\t(regular)\ttime::modified=10\n'
    printf 'dav://test/share/.dotfile\t1\t(regular)\ttime::modified=11\n'
    printf 'dav://test/share/secret.txt\t2\t(regular)\ttime::modified=12\n'
    printf 'dav://test/share/visible.txt\t42\t(regular)\ttime::modified=13\n'
    printf 'dav://test/share/raw-%%FF\t3\t(regular)\ttime::modified=14\n'
    printf 'dav://test/share/sub\t0\t(directory)\ttime::modified=15\n'
    printf 'dav://test/share/loop\t5\t(symlink)\tstandard::symlink-target=.. time::modified=16\n'
    ;;
  */share/sub)
    printf 'dav://test/share/sub/nested.txt\t99\t(regular)\ttime::modified=17\n'
    ;;
  *) exit 2 ;;
esac
"#,
            log = log.display()
        ),
    );
    for hidden in [false, true] {
        let _ = std::fs::remove_file(&log);
        let mut session = open_gvfs(&d, &root, &fake, hidden, None);
        session.join_walk();
        let calls = std::fs::read_to_string(&log).unwrap().lines().count();
        assert_eq!(calls, 2, "root and sub only; loop symlink never descended");
        let index = session.index.lock().unwrap();
        assert_eq!(index.partial, None);
        let mut actual: Vec<(Vec<u8>, bool)> = (0..index.len())
            .map(|row| (index.raw(row), index.is_dir(row)))
            .collect();
        let mut expected = vec![
            (b"visible.txt".to_vec(), false),
            (b"sub".to_vec(), true),
            (b"sub/nested.txt".to_vec(), false),
            (b"loop".to_vec(), false),
        ];
        if hidden {
            expected.extend([
                (b".hidden".to_vec(), false),
                (b".dotfile".to_vec(), false),
                (b"secret.txt".to_vec(), false),
                (b"raw-\xff".to_vec(), false),
            ]);
        }
        actual.sort();
        expected.sort();
        assert_eq!(actual, expected);
        let vis = (0..index.len())
            .find(|&r| index.raw(r) == b"visible.txt")
            .unwrap();
        let (stat, is_link, _) = index.gio_for_row(vis).expect("gio metadata cached");
        assert_eq!((stat.size, stat.mtime, is_link), (42, 13, false));
        let link = (0..index.len()).find(|&r| index.raw(r) == b"loop").unwrap();
        let (_, is_link, target) = index.gio_for_row(link).expect("link metadata cached");
        assert_eq!((is_link, target.as_str()), (true, ".."));
    }
}

#[test]
fn gvfs_walk_runs_a_few_folders_at_a_time() {
    let d = TestDir::new("gvfs-search-conc");
    let root = share_dir(&d);
    let gate = d.dir("gate");
    let peak_file = d.join("peak.log");
    let fake = script(
        &d,
        "fake-gio",
        &format!(
            r#"#!/bin/sh
dir="$7"
case "$dir" in
  */share)
    for i in 0 1 2 3 4 5 6 7; do
      printf 'dav://test/share/d%d\t0\t(directory)\ttime::modified=10\n' "$i"
    done ;;
  */share/d*)
    name=$(basename "$dir")
    touch "{gate}/in_$name"
    i=0
    while [ "$i" -lt 200 ]; do
      n=$(ls -1 "{gate}"/in_* 2>/dev/null | wc -l)
      printf '%s\n' "$n" >> "{peak}"
      [ "$n" -ge 2 ] && break
      sleep 0.01
      i=$((i + 1))
    done
    rm -f "{gate}/in_$name"
    printf 'dav://test/share/%s/f.txt\t5\t(regular)\ttime::modified=20\n' "$name" ;;
esac
"#,
            gate = gate.display(),
            peak = peak_file.display(),
        ),
    );
    let mut session = open_gvfs(&d, &root, &fake, false, None);
    session.join_walk();
    assert_eq!(session.indexed(), 16, "8 dirs + 8 files");
    let max_active = std::fs::read_to_string(&peak_file)
        .unwrap()
        .lines()
        .filter_map(|line| line.trim().parse::<usize>().ok())
        .max()
        .unwrap_or(0);
    assert!(
        (2..=GVFS_WALK_THREADS).contains(&max_active),
        "expected bounded concurrency in 2..={GVFS_WALK_THREADS}, observed {max_active}"
    );
}

#[test]
fn gvfs_walk_cancel_kills_running_gio_child() {
    let d = TestDir::new("gvfs-search-cancel");
    let root = share_dir(&d);
    let pid_file = d.join("gio.pid");
    let fake = script(
        &d,
        "fake-gio",
        &format!(
            "#!/bin/sh\necho $$ > \"{}\"\nexec sleep 60\n",
            pid_file.display()
        ),
    );
    let mut session = open_gvfs(&d, &root, &fake, false, None);
    let wait_deadline = Instant::now() + Duration::from_secs(5);
    let pid: i32 = loop {
        if let Ok(text) = std::fs::read_to_string(&pid_file)
            && let Ok(pid) = text.trim().parse::<i32>()
        {
            break pid;
        }
        assert!(Instant::now() < wait_deadline, "gio child never wrote pid");
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(session.cancel_walk().is_some());
    assert_eq!(session.partial_reason(), Some("cancelled"));
    let kill_deadline = Instant::now() + Duration::from_secs(5);
    while Path::new(&format!("/proc/{pid}")).exists() {
        assert!(
            Instant::now() < kill_deadline,
            "cancelled gio child {pid} stayed alive"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let mount = iomount::mount_key(&root, &gvfs_body(&d));
    assert!(!iomount::is_stuck(&mount, iomount::STUCK_TTL));
}

#[test]
fn gvfs_walk_silence_timeout_allows_slow_stream_and_bounds_hung_server() {
    let d = TestDir::new("gvfs-search-silence");
    let root = share_dir(&d);
    let slow = script(
        &d,
        "slow-gio",
        r#"#!/bin/sh
for i in 1 2 3 4; do
  printf 'dav://test/share/f%d.txt\t%d\t(regular)\ttime::modified=10\n' "$i" "$i"
  sleep 0.12
done
"#,
    );
    let mut session = open_gvfs(&d, &root, &slow, false, Some(Duration::from_millis(350)));
    session.join_walk();
    assert_eq!(
        session.indexed(),
        4,
        "slow but active stream must not time out"
    );
    assert_eq!(session.partial_reason(), None);

    let d2 = TestDir::new("gvfs-search-hung");
    let root2 = share_dir(&d2);
    let calls = d2.join("calls.log");
    let hung = script(
        &d2,
        "hung-gio",
        &format!(
            r#"#!/bin/sh
dir="$7"
printf '%s\n' "$dir" >> "{calls}"
case "$dir" in
  */share)
    for i in 0 1 2 3 4 5; do
      printf 'dav://test/share/s%d\t0\t(directory)\ttime::modified=10\n' "$i"
    done ;;
  *) exec sleep 60 ;;
esac
"#,
            calls = calls.display(),
        ),
    );
    let mut session2 = open_gvfs(&d2, &root2, &hung, false, Some(Duration::from_millis(150)));
    session2.join_walk();
    assert_eq!(session2.partial_reason(), Some("unreadable"));
    let total_calls = std::fs::read_to_string(&calls).unwrap().lines().count();
    assert!(
        total_calls <= 1 + GVFS_WALK_THREADS,
        "queued siblings must not retry after share timeout, saw {total_calls} calls"
    );
    iomount::clear_stuck(&iomount::mount_key(&root2, &gvfs_body(&d2)));
}

#[test]
fn gvfs_walk_single_denied_subdir_keeps_siblings() {
    let d = TestDir::new("gvfs-search-denied");
    let root = share_dir(&d);
    let fake = script(
        &d,
        "denied-gio",
        r#"#!/bin/sh
dir="$7"
case "$dir" in
  */share)
    printf 'dav://test/share/ok_a\t0\t(directory)\ttime::modified=10\n'
    printf 'dav://test/share/denied\t0\t(directory)\ttime::modified=10\n'
    printf 'dav://test/share/ok_b\t0\t(directory)\ttime::modified=10\n' ;;
  */share/ok_a) printf 'dav://test/share/ok_a/a.txt\t1\t(regular)\ttime::modified=10\n' ;;
  */share/ok_b) printf 'dav://test/share/ok_b/b.txt\t2\t(regular)\ttime::modified=10\n' ;;
  *) exit 2 ;;
esac
"#,
    );
    let mut session = open_gvfs(&d, &root, &fake, false, None);
    session.join_walk();
    assert_eq!(session.partial_reason(), Some("unreadable"));
    let index = session.index.lock().unwrap();
    let mut paths: Vec<String> = (0..index.len()).map(|row| index.path(row)).collect();
    paths.sort();
    assert_eq!(
        paths,
        ["denied", "ok_a", "ok_a/a.txt", "ok_b", "ok_b/b.txt"]
    );
}
