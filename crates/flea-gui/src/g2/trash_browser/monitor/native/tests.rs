use super::*;
use async_channel::{Receiver, TryRecvError};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};

const SETTLE: Duration = Duration::from_millis(120);

struct Fixture {
    root: PathBuf,
    data: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let output = Command::new("mktemp")
            .args(["-d", "-t", "flea-trash-monitor.XXXXXX"])
            .output()
            .unwrap();
        assert!(output.status.success());
        let root = PathBuf::from(std::str::from_utf8(&output.stdout).unwrap().trim());
        assert!(root.is_absolute() && !root.starts_with(std::env::var_os("HOME").unwrap()));
        fs::write(root.join(".flea-test-sandbox"), "").unwrap();
        let data = root.join("missing/share");
        Self { root, data }
    }

    fn write_mounts(&self, extra: &str) -> PathBuf {
        let mounts = self.root.join("mountinfo");
        let temporary = std::env::temp_dir();
        let body = fs::read_to_string("/proc/self/mountinfo").unwrap();
        // Keep the mount for TMPDIR and its ancestors so openat2 can reach the fixture.
        let mut selected: String = flea::mount_table::entries(&body)
            .filter(|m| temporary.starts_with(&m.point))
            .map(|m| {
                format!(
                    "1 0 {} / {} rw - {} {} rw\n",
                    m.device,
                    m.point.display(),
                    m.kind,
                    m.source
                )
            })
            .collect();
        selected.push_str(extra);
        fs::write(&mounts, selected).unwrap();
        mounts
    }

    fn start(&self) -> Started {
        let mounts = self.write_mounts("");
        start_with(self.trash(), File::open(mounts).unwrap(), |_| {
            Err(io::Error::other("unexpected handover"))
        })
    }

    fn start_with_handover(
        &self,
        extra_mounts: &str,
        fallback: impl FnOnce(Sender<Heard>) -> io::Result<Monitor> + Send + 'static,
    ) -> (PathBuf, Started) {
        let mounts = self.write_mounts(extra_mounts);
        let started = start_with(self.trash(), File::open(&mounts).unwrap(), fallback);
        (mounts, started)
    }

    fn trash(&self) -> PathBuf {
        self.data.join("Trash")
    }

    fn create_trash(&self) -> PathBuf {
        let trash = self.trash();
        fs::create_dir_all(trash.join("files")).unwrap();
        fs::create_dir_all(trash.join("info")).unwrap();
        trash
    }

    fn move_out(&self, path: &Path) {
        assert!(path.is_absolute() && path.starts_with(&self.root));
        fs::rename(path, self.root.join("retired")).unwrap();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        assert!(self.root.is_absolute() && self.root.join(".flea-test-sandbox").is_file());
        fs::remove_dir_all(&self.root).unwrap();
    }
}

fn next(receiver: &Receiver<Heard>) -> Heard {
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        match receiver.try_recv() {
            Ok(heard) => return heard,
            Err(TryRecvError::Empty) if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(1));
            }
            other => panic!("monitor did not answer: {other:?}"),
        }
    }
}

fn settled(receiver: &Receiver<Heard>, count: u64) {
    assert_eq!(next(receiver), Heard::Changed);
    assert_eq!(next(receiver), Heard::Count(count));
}

fn quiet(receiver: &Receiver<Heard>) {
    thread::sleep(SETTLE * 2);
    assert_eq!(receiver.try_recv(), Err(TryRecvError::Empty));
}

fn wait_closed(receiver: &Receiver<Heard>) {
    let deadline = Instant::now() + Duration::from_secs(4);
    while !receiver.is_closed() {
        assert!(Instant::now() < deadline, "monitor did not shut down");
        thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn missing_chain_starts_empty_and_arms_new_trash_without_sibling_notifications() {
    let fixture = Fixture::new();
    let (_monitor, heard) = fixture.start().unwrap();
    assert_eq!(next(&heard), Heard::Count(0));
    fs::create_dir(fixture.root.join("other-app")).unwrap();
    quiet(&heard);
    fs::create_dir_all(&fixture.data).unwrap();
    quiet(&heard);
    fs::write(fixture.data.join("other_app"), "").unwrap();
    quiet(&heard);
    let trash = fixture.create_trash();
    fs::write(trash.join("files/orphan"), "").unwrap();
    settled(&heard, 1);
}

#[test]
fn an_intermediate_file_can_be_replaced_by_the_missing_trash_chain() {
    let fixture = Fixture::new();
    let blocked = fixture.data.parent().unwrap();
    fs::write(blocked, "").unwrap();
    let (_monitor, heard) = fixture.start().unwrap();
    assert_eq!(next(&heard), Heard::Count(0));
    quiet(&heard);
    fixture.move_out(blocked);
    let trash = fixture.create_trash();
    fs::write(trash.join("files/new"), "").unwrap();
    settled(&heard, 1);
    quiet(&heard);
}

#[test]
fn burst_settles_once_and_counts_only_direct_files_entries() {
    let fixture = Fixture::new();
    let trash = fixture.create_trash();
    let (_monitor, heard) = fixture.start().unwrap();
    assert_eq!(next(&heard), Heard::Count(0));
    fs::write(trash.join("info/orphan.trashinfo"), "").unwrap();
    fs::write(trash.join("files/.hidden"), "").unwrap();
    symlink("missing", trash.join("files/link")).unwrap();
    fs::create_dir(trash.join("files/dir")).unwrap();
    fs::write(trash.join("files/dir/descendant"), "").unwrap();
    fs::rename(trash.join("files/.hidden"), trash.join("hidden")).unwrap();
    settled(&heard, 2);
    quiet(&heard);
}

#[test]
fn moving_the_trash_away_and_creating_it_again_rearms_watches() {
    let fixture = Fixture::new();
    let trash = fixture.create_trash();
    fs::write(trash.join("files/old"), "").unwrap();
    let (_monitor, heard) = fixture.start().unwrap();
    assert_eq!(next(&heard), Heard::Count(1));
    fixture.move_out(&trash);
    settled(&heard, 0);
    let trash = fixture.create_trash();
    fs::write(trash.join("files/new"), "").unwrap();
    settled(&heard, 1);
    fs::write(trash.join("files/next"), "").unwrap();
    settled(&heard, 2);
}

#[test]
fn drop_wakes_idle_poll_and_the_worker_exits() {
    let fixture = Fixture::new();
    let (monitor, heard) = fixture.start().unwrap();
    assert_eq!(next(&heard), Heard::Count(0));
    let start = Instant::now();
    drop(monitor);
    assert!(start.elapsed() < Duration::from_millis(200));
    wait_closed(&heard);
}

#[test]
fn native_setup_failure_runs_the_existing_subprocess_path() {
    let mut input = None;
    let (_monitor, heard) = Monitor::with_fallback(
        || {
            start_with(
                PathBuf::from("relative/Trash"),
                File::open("/proc/self/mountinfo")?,
                |_| Err(io::Error::other("unexpected handover")),
            )
        },
        || {
            let (monitor, heard, pipe) = super::super::controlled(vec![
                "sh".into(),
                "-c".into(),
                "echo 'trash::item-count: 9'".into(),
            ]);
            input = Some(pipe);
            Ok((monitor, heard))
        },
    )
    .unwrap();
    assert!(input.is_some());
    assert_eq!(next(&heard), Heard::Count(9));
}

#[test]
fn fuseblk_mount_refuses_native_setup_and_falls_back_to_gio() {
    let fixture = Fixture::new();
    let mounts =
        fixture.write_mounts("99 1 8:32 / /run/media/test/ntfs rw - fuseblk /dev/sdb1 rw\n");
    let mut input = None;
    let (_monitor, heard) = Monitor::with_fallback(
        || {
            start_with(fixture.trash(), File::open(&mounts)?, |_| {
                Err(io::Error::other("unexpected handover"))
            })
        },
        || {
            let (monitor, heard, pipe) = super::super::controlled(vec![
                "sh".into(),
                "-c".into(),
                "echo 'trash::item-count: 9'".into(),
            ]);
            input = Some(pipe);
            Ok((monitor, heard))
        },
    )
    .unwrap();
    assert!(input.is_some());
    assert_eq!(next(&heard), Heard::Count(9));
}

fn assert_mid_run_handover(added_mount: &str) {
    let fixture = Fixture::new();
    let trash = fixture.create_trash();
    let (pipe_tx, pipe_rx) = mpsc::channel();
    let (mounts, started) = fixture.start_with_handover("", move |heard| {
        let (monitor, pipe) = super::super::controlled_into(
            vec![
                "sh".into(),
                "-c".into(),
                "echo 'trash::item-count: 7'".into(),
            ],
            Refresh::Changed,
            heard,
        );
        pipe_tx.send(pipe).unwrap();
        Ok(monitor)
    });
    let (monitor, heard) = started.unwrap();
    assert_eq!(next(&heard), Heard::Count(0));
    let mut mount_file = OpenOptions::new().append(true).open(&mounts).unwrap();
    mount_file.write_all(added_mount.as_bytes()).unwrap();
    drop(mount_file);
    fs::write(trash.join("files/trigger"), "").unwrap();
    settled(&heard, 7);
    let mut gio_pipe = pipe_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    gio_pipe.write_all(b"changed\n").unwrap();
    gio_pipe.flush().unwrap();
    settled(&heard, 7);
    let start = Instant::now();
    drop(monitor);
    assert!(start.elapsed() < Duration::from_millis(500));
}

#[test]
fn mountinfo_adding_fuseblk_or_external_fuse_hands_over_to_gio_mid_run() {
    assert_mid_run_handover("99 1 8:32 / /run/media/test/ntfs rw - fuseblk /dev/sdb1 rw\n");
    assert_mid_run_handover("99 1 0:66 / /mnt/remote rw - fuse.sshfs host:/export rw\n");
}

#[test]
fn drop_returns_while_handover_is_blocked_and_reaps_late_fallback() {
    let fixture = Fixture::new();
    let trash = fixture.create_trash();
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let (pipe_tx, pipe_rx) = mpsc::channel();
    let (mounts, started) = fixture.start_with_handover("", move |heard| {
        entered_tx.send(()).unwrap();
        release_rx.recv().unwrap();
        let (monitor, pipe) =
            super::super::controlled_into(vec!["true".into()], Refresh::Changed, heard);
        pipe_tx.send(pipe).unwrap();
        Ok(monitor)
    });
    let (monitor, heard) = started.unwrap();
    let Source::Native { _running: running } = &monitor.source else {
        panic!("expected native monitor");
    };
    let handed = Arc::clone(&running.handed);
    assert_eq!(next(&heard), Heard::Count(0));
    let mut mount_file = OpenOptions::new().append(true).open(mounts).unwrap();
    mount_file
        .write_all(b"99 1 0:66 / /mnt/remote rw - fuse.sshfs host:/export rw\n")
        .unwrap();
    drop(mount_file);
    fs::write(trash.join("files/trigger"), "").unwrap();

    let timeout = Duration::from_secs(2);
    entered_rx.recv_timeout(timeout).unwrap();
    let (dropped_tx, dropped_rx) = mpsc::channel();
    let dropper = thread::spawn(move || {
        drop(monitor);
        dropped_tx.send(()).unwrap();
    });
    let dropped = dropped_rx.recv_timeout(timeout);
    release_tx.send(()).unwrap();
    dropper.join().unwrap();
    dropped.expect("dropping the monitor waited for handover");

    let mut pipe = pipe_rx.recv_timeout(timeout).unwrap();
    wait_closed(&heard);
    assert_eq!(
        pipe.write(b"changed\n").unwrap_err().kind(),
        io::ErrorKind::BrokenPipe
    );
    let handed = handed.lock().unwrap();
    assert!(handed.stopped && handed.fallback.is_none());
}

#[test]
fn symlinked_home_trash_and_files_fall_back_to_gio() {
    let fixture = Fixture::new();
    let target = fixture.root.join("real-trash");
    fs::create_dir_all(target.join("files")).unwrap();
    fs::write(target.join("files/item"), "").unwrap();
    fs::create_dir_all(&fixture.data).unwrap();
    symlink(&target, fixture.trash()).unwrap();
    let mounts = fixture.write_mounts("");

    let mut input = None;
    let (_monitor, heard) = Monitor::with_fallback(
        || {
            start_with(fixture.trash(), File::open(&mounts)?, |_| {
                Err(io::Error::other("unexpected handover"))
            })
        },
        || {
            let (monitor, heard, pipe) = super::super::controlled(vec![
                "sh".into(),
                "-c".into(),
                "echo 'trash::item-count: 4'".into(),
            ]);
            input = Some(pipe);
            Ok((monitor, heard))
        },
    )
    .unwrap();
    assert!(input.is_some());
    assert_eq!(next(&heard), Heard::Count(4));

    let second = Fixture::new();
    let real_files = second.root.join("real-files");
    fs::create_dir_all(&real_files).unwrap();
    fs::write(real_files.join("item"), "").unwrap();
    fs::create_dir_all(second.trash()).unwrap();
    symlink(&real_files, second.trash().join("files")).unwrap();
    let second_mounts = second.write_mounts("");
    let mut second_input = None;
    let (_second_monitor, second_heard) = Monitor::with_fallback(
        || {
            start_with(second.trash(), File::open(&second_mounts)?, |_| {
                Err(io::Error::other("unexpected handover"))
            })
        },
        || {
            let (monitor, heard, pipe) = super::super::controlled(vec![
                "sh".into(),
                "-c".into(),
                "echo 'trash::item-count: 5'".into(),
            ]);
            second_input = Some(pipe);
            Ok((monitor, heard))
        },
    )
    .unwrap();
    assert!(second_input.is_some());
    assert_eq!(next(&second_heard), Heard::Count(5));
}
