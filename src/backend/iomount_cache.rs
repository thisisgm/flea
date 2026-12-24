use crate::backend::child::{poll, PollFd};
use crate::backend::mountinfo::MountTable;
use std::{
    cell::RefCell,
    fs::File,
    io::{self, Read},
    os::fd::AsRawFd,
    sync::Arc,
    time::{Duration, Instant},
};

const POLLPRI: i16 = 2;
const MOUNTINFO: &str = "/proc/self/mountinfo";
const MOUNTINFO_TTL: Duration = Duration::from_secs(1);

pub(crate) struct MountSnapshot {
    pub(crate) body: Arc<str>,
    pub(crate) table: Arc<MountTable>,
}

impl MountSnapshot {
    pub(crate) fn from_body(body: String) -> Arc<Self> {
        let body: Arc<str> = body.into();
        let table = Arc::new(MountTable::parse_shared(Arc::clone(&body)));
        Arc::new(Self { body, table })
    }
}

#[derive(Default)]
struct Cache<T> {
    snapshot: Option<(Instant, T, Arc<MountSnapshot>)>,
}

impl<T> Cache<T> {
    fn read_snapshot(
        &mut self,
        now: Instant,
        unchanged: impl FnOnce(&T) -> bool,
        reload: impl FnOnce() -> io::Result<(T, String)>,
    ) -> io::Result<Arc<MountSnapshot>> {
        if let Some((at, source, snap)) = &self.snapshot
            && now.duration_since(*at) < MOUNTINFO_TTL
            && unchanged(source)
        {
            return Ok(Arc::clone(snap));
        }
        let previous = self.snapshot.take();
        let (source, body) = reload()?;
        if body.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "empty mount table",
            ));
        }
        let snap = match previous {
            Some((_, _, old)) if &*old.body == body.as_str() => old,
            _ => MountSnapshot::from_body(body),
        };
        self.snapshot = Some((now, source, Arc::clone(&snap)));
        Ok(snap)
    }

    #[cfg(test)]
    fn read(
        &mut self,
        now: Instant,
        unchanged: impl FnOnce(&T) -> bool,
        reload: impl FnOnce() -> io::Result<(T, String)>,
    ) -> io::Result<Arc<str>> {
        self.read_snapshot(now, unchanged, reload)
            .map(|snap| Arc::clone(&snap.body))
    }
}

thread_local! {
    static MOUNTS: RefCell<Cache<File>> = const { RefCell::new(Cache { snapshot: None }) };
}

pub(crate) fn mount_snapshot() -> io::Result<Arc<MountSnapshot>> {
    #[cfg(test)]
    if let Some(kind) = MOUNTINFO_FAILURE.get() {
        return Err(io::Error::new(kind, "fixture mount table read failed"));
    }
    #[cfg(test)]
    if let Some(snap) = super::TEST_BODY.with(|slot| slot.borrow().clone()) {
        return Ok(snap);
    }
    MOUNTS.with_borrow_mut(|cache| cache.read_snapshot(Instant::now(), unchanged, load))
}

pub(crate) fn mountinfo() -> io::Result<Arc<str>> {
    mount_snapshot().map(|snap| Arc::clone(&snap.body))
}

pub(crate) fn mount_table() -> io::Result<Arc<MountTable>> {
    mount_snapshot().map(|snap| Arc::clone(&snap.table))
}

// Reuses the pre-parsed table when body borrows the thread's live cached snapshot (ABA-free because the cache owns the Arc<str>).
pub(crate) fn cached_table_for(body: &str) -> Option<Arc<MountTable>> {
    if body.is_empty() {
        return Some(MountTable::empty());
    }
    let ptr = body.as_ptr();
    let len = body.len();
    #[cfg(test)]
    if let Some(table) = super::TEST_BODY.with(|slot| {
        slot.borrow()
            .as_ref()
            .filter(|snap| snap.body.as_ptr() == ptr && snap.body.len() == len)
            .map(|snap| Arc::clone(&snap.table))
    }) {
        return Some(table);
    }
    MOUNTS.with_borrow(|cache| {
        cache
            .snapshot
            .as_ref()
            .filter(|(_, _, snap)| snap.body.as_ptr() == ptr && snap.body.len() == len)
            .map(|(_, _, snap)| Arc::clone(&snap.table))
    })
}

// The open proc fd reports mount changes as POLLPRI/POLLERR, independently of the TTL.
fn unchanged(source: &File) -> bool {
    let mut watch = PollFd {
        fd: source.as_raw_fd(),
        events: POLLPRI,
        revents: 0,
    };
    // SAFETY: The aligned stack pointer refers to one PollFd (nfds = 1) for the synchronous call, and fd is borrowed from the open source file.
    unsafe { poll(&mut watch, 1, 0) == 0 }
}

fn load() -> io::Result<(File, String)> {
    #[cfg(test)]
    crate::backend::mountinfo::count_read();
    let mut source = File::open(MOUNTINFO)?;
    let mut body = String::new();
    source.read_to_string(&mut body)?;
    Ok((source, body))
}

#[cfg(test)]
pub(crate) fn with_mountinfo_failure<T>(f: impl FnOnce() -> T) -> T {
    let previous = MOUNTINFO_FAILURE.replace(Some(io::ErrorKind::PermissionDenied));
    struct Restore(Option<io::ErrorKind>);
    impl Drop for Restore {
        fn drop(&mut self) {
            MOUNTINFO_FAILURE.set(self.0);
        }
    }
    let _restore = Restore(previous);
    f()
}

#[cfg(test)]
thread_local! {
    static MOUNTINFO_FAILURE: std::cell::Cell<Option<io::ErrorKind>> = const {
        std::cell::Cell::new(None)
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_mountinfo_read_answers_peek_and_metadata_requests() {
        use crate::backend::{events, metareq, opsreq::OpMsg, peek, state::Tables};
        use crate::json::field_bool;

        let dir = crate::backend::testdir::TestDir::new("mount-table");
        let path = dir.path().to_path_buf();
        let tb = Tables::load();
        let (events, peeks) = events::channel();
        let (tx, metadata) = std::sync::mpsc::channel();
        with_mountinfo_failure(|| {
            peek::worker::Job {
                path: path.to_string_lossy().into_owned(),
                first: 4,
                details: false,
                folder_mtimes: false,
                hidden: false,
                order: peek::Order::wire(false, None, false).unwrap(),
                focus: String::new(),
                watch: None,
                tx: events,
                mime: Arc::clone(&tb.mime),
                icons: Arc::clone(&tb.icons),
            }
            .run();
            metareq::Workers::default().submit(
                None,
                metareq::Job {
                    path,
                    row: 4,
                    text: true,
                    media: false,
                    archive: None,
                    token: 12,
                    tx,
                },
            );
        });

        let wait = Duration::from_secs(1);
        let events::Event::PeekResult(peek) = peeks.recv_timeout(wait).unwrap() else {
            panic!("expected a peek result");
        };
        assert!(field_bool(&peek, "failed"));
        let OpMsg::Meta { line } = metadata.recv_timeout(wait).unwrap() else {
            panic!("expected a metadata result");
        };
        assert!(field_bool(&line, "lfailed") && field_bool(&line, "afailed"));
    }

    #[test]
    fn mountinfo_pollpri_reports_unchanged_and_detects_a_private_mount_event() {
        use std::process::Command;

        const CHILD: &str = "FLEA_TEST_MOUNTINFO_POLL_CHILD";
        let mountinfo = File::open(MOUNTINFO).unwrap();
        assert!(unchanged(&mountinfo));
        if std::env::var_os(CHILD).is_some() {
            let dir = crate::backend::testdir::TestDir::new("mount-pollpri");
            let mounted = Command::new("mount")
                .arg("--bind")
                .arg(dir.path())
                .arg(dir.path())
                .status()
                .unwrap();
            assert!(mounted.success());
            let changed = !unchanged(&mountinfo);
            let unmounted = Command::new("umount").arg(dir.path()).status().unwrap();
            assert!(unmounted.success());
            assert!(changed, "poll must see the private mount event");
            return;
        }

        let name = module_path!().split_once("::").unwrap().1;
        let test = format!(
            "{name}::mountinfo_pollpri_reports_unchanged_and_detects_a_private_mount_event"
        );
        let child = Command::new("unshare")
            .args([
                "--user",
                "--map-root-user",
                "--mount",
                "--propagation",
                "private",
            ])
            .arg(std::env::current_exe().unwrap())
            .args(["--exact", &test, "--nocapture"])
            .env("LC_ALL", "C")
            .env(CHILD, "1")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&child.stderr);
        if !child.status.success()
            && stderr.lines().any(|line| {
                line.starts_with("unshare:") && line.contains("Operation not permitted")
            })
        {
            eprintln!("mount namespace event skipped: unshare returned EPERM");
            return;
        }
        let stdout = String::from_utf8_lossy(&child.stdout);
        assert!(
            child.status.success(),
            "{stdout}
{stderr}"
        );
        assert!(stdout.contains("1 passed"), "{stdout}");
    }

    #[test]
    fn a_mount_change_inside_the_ttl_routes_the_next_stat_through_the_deadline() {
        let now = Instant::now();
        let mut cache = Cache::default();
        let local = "1 0 8:1 / / rw - ext4 /dev/a rw\n";
        let mount = crate::backend::testdir::TestDir::new("mount-cache");
        let path = mount.path();
        let remote = format!(
            "{local}2 1 0:2 / {} rw - fuse.sshfs sshfs rw\n",
            path.display()
        );
        let body = cache
            .read(now, |_| true, || Ok(((), local.into())))
            .unwrap();
        assert!(!super::super::is_remote(path, &body));
        let body = cache.read(now, |_| false, || Ok(((), remote))).unwrap();
        let (release, blocked) = std::sync::mpsc::channel();
        let result = super::super::call_with(
            path,
            &body,
            "window",
            Duration::from_millis(10),
            Duration::ZERO,
            move || blocked.recv_timeout(Duration::from_secs(2)),
        );
        assert!(result.is_err(), "a mounted FUSE stat must leave the loop");
        release.send(()).unwrap();
    }

    #[test]
    fn a_failed_reload_discards_the_old_snapshot_and_retries() {
        let now = Instant::now();
        let mut cache = Cache::default();
        cache
            .read(now, |_| true, || Ok(((), "old".into())))
            .unwrap();
        assert!(cache
            .read(
                now,
                |_| false,
                || Err(io::ErrorKind::PermissionDenied.into())
            )
            .is_err());
        assert_eq!(
            &*cache
                .read(now, |_| true, || Ok(((), "new".into())))
                .unwrap(),
            "new"
        );
    }

    // A scroll asks for several windows a second, and they share one read of the table.
    #[test]
    fn reads_within_a_second_count_once() {
        // A thread of its own has neither a cached table nor a count yet.
        let reads = std::thread::spawn(|| {
            for _ in 0..3 {
                super::mountinfo().unwrap();
            }
            crate::backend::mountinfo::test_reads()
        });
        assert_eq!(reads.join().unwrap(), 1);
    }

    #[test]
    fn unchanged_ttl_reload_reuses_the_existing_table_arc_without_reparsing() {
        let now = Instant::now();
        let later = now + MOUNTINFO_TTL + Duration::from_millis(50);
        let local = "1 0 8:1 / / rw - ext4 /dev/a rw\n";
        let mut cache = Cache::default();
        crate::backend::mountinfo::test_reset();
        let first = cache
            .read_snapshot(now, |_| true, || Ok(((), local.into())))
            .unwrap();
        let second = cache
            .read_snapshot(later, |_| true, || Ok(((), local.into())))
            .unwrap();
        assert!(
            Arc::ptr_eq(&first.table, &second.table),
            "an identical TTL reload reuses the parsed table Arc so Arc::ptr_eq caches stay warm"
        );
        let changed = format!("{local}2 1 0:2 / /mnt/s rw - fuse.sshfs sshfs rw\n");
        let third = cache
            .read_snapshot(later, |_| false, || Ok(((), changed)))
            .unwrap();
        assert!(
            !Arc::ptr_eq(&second.table, &third.table),
            "a changed mount table allocates and parses a fresh Arc"
        );
    }
}
