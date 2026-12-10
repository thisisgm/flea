use super::*;
use async_channel::{Receiver, TryRecvError};
use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::Command;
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

    fn start(&self) -> Started {
        let mounts = self.root.join("mountinfo");
        let temporary = std::env::temp_dir();
        let body = fs::read_to_string("/proc/self/mountinfo").unwrap();
        // Keep the mount for TMPDIR and its ancestors so openat2 can reach the fixture.
        let selected: String = flea::mount_table::entries(&body)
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
        fs::write(&mounts, selected).unwrap();
        start_with(self.trash(), File::open(mounts).unwrap())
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
fn drop_wakes_idle_poll_and_joins_before_returning() {
    let fixture = Fixture::new();
    let (monitor, heard) = fixture.start().unwrap();
    assert_eq!(next(&heard), Heard::Count(0));
    let start = Instant::now();
    drop(monitor);
    assert!(start.elapsed() < Duration::from_millis(200));
    assert_eq!(heard.try_recv(), Err(TryRecvError::Closed));
}

#[test]
fn native_setup_failure_runs_the_existing_subprocess_path() {
    let mut input = None;
    let (_monitor, heard) = Monitor::with_fallback(
        || {
            start_with(
                PathBuf::from("relative/Trash"),
                File::open("/proc/self/mountinfo")?,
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
