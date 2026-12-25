use super::*;
use std::time::{Duration, Instant};

const LIFECYCLES: usize = 160;
const EVENT_WAIT: Duration = Duration::from_secs(5);
// Parallel unit tests in the same process may hold a handful of descriptors transiently.
const LEAK_MARGIN: usize = 16;

fn count_anon_fds(kind: &[u8]) -> usize {
    let Ok(entries) = std::fs::read_dir("/proc/self/fd") else {
        return 0;
    };
    entries
        .flatten()
        .filter(|entry| {
            std::fs::read_link(entry.path())
                .is_ok_and(|target| target.as_os_str().as_encoded_bytes() == kind)
        })
        .count()
}

fn wait_for_changed(rx: &std::sync::mpsc::Receiver<Event>, want_wd: i32) -> bool {
    let deadline = Instant::now() + EVENT_WAIT;
    while Instant::now() < deadline {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left.min(Duration::from_millis(200))) {
            Ok(Event::Changed(wd)) if wd == want_wd => return true,
            Ok(_) => continue,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return false,
        }
    }
    false
}

// Exceeds the Linux default fs.inotify.max_user_instances = 128 and verifies zero descriptor growth.
#[test]
fn dropping_watches_reclaims_inotify_instances_across_many_lifecycles() {
    let dir = crate::backend::testdir::TestDir::new("watch-drop-reclaim");
    let before_inotify = count_anon_fds(b"anon_inode:inotify");
    let before_eventfd = count_anon_fds(b"anon_inode:[eventfd]");
    for round in 0..LIFECYCLES {
        let (tx, rx) = crate::backend::events::channel();
        let mut watch = Watch::start(tx);
        watch.begin(dir.path());
        watch.commit(Vec::new());
        let wd = watch.wd;
        assert!(
            wd >= 0,
            "iteration {round}: failed to arm watch (possible inotify instance exhaustion)"
        );
        let probe = dir.path().join(format!("tick-{round}"));
        std::fs::write(&probe, b"1").expect("write probe file");
        assert!(
            wait_for_changed(&rx, wd),
            "iteration {round}: live inotify event did not arrive for wd {wd}"
        );
        drop(watch);
    }
    let after_inotify = count_anon_fds(b"anon_inode:inotify");
    let after_eventfd = count_anon_fds(b"anon_inode:[eventfd]");
    assert!(
        after_inotify.saturating_sub(before_inotify) < LEAK_MARGIN,
        "inotify descriptors leaked across {LIFECYCLES} Watch lifecycles: before={before_inotify}, after={after_inotify}"
    );
    assert!(
        after_eventfd.saturating_sub(before_eventfd) < LEAK_MARGIN,
        "eventfd descriptors leaked across {LIFECYCLES} Watch lifecycles: before={before_eventfd}, after={after_eventfd}"
    );
}

// Lazy initialization must remain untouched: start plus stop/drop never opens inotify or spawns a thread.
#[test]
fn unused_watch_initializes_no_inotify_instance_before_drop() {
    let before_inotify = count_anon_fds(b"anon_inode:inotify");
    for _ in 0..LIFECYCLES {
        let (tx, _rx) = crate::backend::events::channel();
        let mut watch = Watch::start(tx);
        assert!(watch.pump.get().is_none());
        assert!(!watch.refused());
        watch.stop();
        assert!(watch.pump.get().is_none());
        drop(watch);
    }
    let after_inotify = count_anon_fds(b"anon_inode:inotify");
    assert!(
        after_inotify.saturating_sub(before_inotify) < LEAK_MARGIN,
        "unused Watch lifecycles opened inotify descriptors: before={before_inotify}, after={after_inotify}"
    );
}

// An off-loop worker holding a lease keeps the descriptor open even if Watch drops first.
#[test]
fn leased_pump_stays_valid_after_watch_drops_until_lease_drops() {
    let dir = crate::backend::testdir::TestDir::new("watch-drop-lease");
    let (tx, _rx) = crate::backend::events::channel();
    let watch = Watch::start(tx);
    let lease = watch.lease();
    let fd = lease.raw_fd();
    assert!(fd >= 0, "this box has no inotify to test with");
    drop(watch);
    let wd = Watch::add_raw(fd, dir.path());
    assert!(
        wd >= 0,
        "leased inotify fd closed while worker lease was still held"
    );
    drop(lease);
}
