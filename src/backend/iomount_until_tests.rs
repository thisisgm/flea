use super::*;
use crate::backend::iomount;
use crate::backend::testdir::TestDir;
use std::sync::atomic::AtomicUsize;

// A drive that answers no call until the test lets it, and how many calls it holds.
#[derive(Default)]
struct Silent {
    open: AtomicBool,
    asked: AtomicUsize,
    held: AtomicUsize,
}

impl Silent {
    fn look(self: &Arc<Self>) -> impl FnOnce() + Send + 'static {
        let drive = Arc::clone(self);
        move || {
            drive.asked.fetch_add(1, Ordering::SeqCst);
            drive.held.fetch_add(1, Ordering::SeqCst);
            while !drive.open.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(1));
            }
            drive.held.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

impl Drop for Silent {
    fn drop(&mut self) {
        self.open.store(true, Ordering::SeqCst);
    }
}

fn until(what: impl Fn() -> bool) {
    let started = Instant::now();
    while !what() {
        assert!(started.elapsed() < Duration::from_secs(10), "it never came");
        std::thread::sleep(Duration::from_millis(1));
    }
}

// The caller leaves at its cancel, and the call it left behind keeps the drive's one slot until the drive answers it.
#[test]
fn cancelled_calls_to_a_silent_drive_share_one_worker() {
    let d = TestDir::new("untilslot");
    let _mount = iomount::test_hold_body(format!("1 0 0:0 / / rw - ext4 /dev/a rw\n2 1 0:77 / {} rw - fuse.sshfs me@nas:/ rw\n", d.path().display()));
    let table = iomount::mount_table().unwrap();
    let (at, drive) = (d.join("folder"), Arc::new(Silent::default()));
    for round in 0..4 {
        let cancel = Arc::new(AtomicBool::new(false));
        let (late, seen) = (Arc::clone(&cancel), Arc::clone(&drive));
        let canceller = std::thread::spawn(move || {
            until(|| seen.held.load(Ordering::SeqCst) > 0);
            std::thread::sleep(Duration::from_millis(60));
            late.store(true, Ordering::SeqCst);
        });
        let started = Instant::now();
        let error = call_nofollow_until(&at, &table, "copy", &cancel, drive.look()).unwrap_err();
        canceller.join().unwrap();
        assert_eq!(error.msg, "cancelled", "round {round}");
        assert!(started.elapsed() < Duration::from_secs(2), "round {round}: {:?}", started.elapsed());
        assert!(!is_stuck(d.path(), STUCK_TTL), "a cancel says nothing about the drive");
        assert_eq!(drive.asked.load(Ordering::SeqCst), 1, "round {round}: calls left on the silent drive");
    }
    // The other calls never reached the drive, and once it answers the slot is free for the next one.
    drive.open.store(true, Ordering::SeqCst);
    let live = AtomicBool::new(false);
    assert_eq!(call_nofollow_until(&at, &table, "copy", &live, || 7).unwrap(), 7);
    assert_eq!((drive.asked.load(Ordering::SeqCst), drive.held.load(Ordering::SeqCst)), (1, 0));
}

// Two drives do not wait for each other, and a local call waits for neither.
#[test]
fn a_silent_drive_holds_up_no_other_one() {
    let d = TestDir::new("untilother");
    let (silent, other) = (d.dir("silent"), d.dir("other"));
    let _mount = iomount::test_hold_body(format!(
        "1 0 0:0 / / rw - ext4 /dev/a rw\n2 1 0:77 / {} rw - nfs4 a:/ rw\n3 1 0:78 / {} rw - nfs4 b:/ rw\n", silent.display(), other.display()));
    let table = iomount::mount_table().unwrap();
    let (drive, cancel) = (Arc::new(Silent::default()), Arc::new(AtomicBool::new(false)));
    let (late, seen) = (Arc::clone(&cancel), Arc::clone(&drive));
    let canceller = std::thread::spawn(move || {
        until(|| seen.held.load(Ordering::SeqCst) > 0);
        late.store(true, Ordering::SeqCst);
    });
    assert!(call_nofollow_until(&silent.join("folder"), &table, "copy", &cancel, drive.look()).is_err());
    canceller.join().unwrap();
    let (live, started) = (AtomicBool::new(false), Instant::now());
    assert_eq!(call_nofollow_until(&other.join("folder"), &table, "copy", &live, || 7).unwrap(), 7);
    assert_eq!(call_nofollow_until(d.path(), &table, "copy", &live, || 8).unwrap(), 8);
    assert!(started.elapsed() < Duration::from_secs(2));
    drive.open.store(true, Ordering::SeqCst);
}
