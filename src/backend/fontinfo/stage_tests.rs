use super::*;
use crate::backend::testdir::TestDir;
use std::cell::Cell;
use std::io;
use std::sync::Arc;

// Serves one chunk per read and counts them, with a hook that runs inside each read.
struct Scripted<F> {
    chunk: &'static [u8],
    reads: usize,
    served: Arc<AtomicU64>,
    during: F,
}

impl<F: FnMut(u64)> Read for Scripted<F> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.served.load(Ordering::SeqCst) >= self.reads as u64 {
            return Ok(0);
        }
        (self.during)(self.served.fetch_add(1, Ordering::SeqCst) + 1);
        buf[..self.chunk.len()].copy_from_slice(self.chunk);
        Ok(self.chunk.len())
    }
}

struct Rig {
    _d: TestDir,
    font: PathBuf,
    mount: PathBuf,
    work: PathBuf,
    table: Arc<MountTable>,
    lane: &'static AtomicU64,
    served: Arc<AtomicU64>,
    left: Cell<usize>,
}

impl Rig {
    fn new(name: &str) -> Rig {
        let d = TestDir::new(name);
        let (mount, work) = (d.dir("remote"), d.dir("work"));
        let _held = iomount::test_hold_body(format!(
            "1 0 8:1 / / rw - ext4 /dev/a rw\n2 1 0:2 / {} rw - fuse.sshfs sshfs rw\n",
            mount.display()
        ));
        Rig {
            _d: d,
            font: mount.join("Slow.ttf"),
            mount,
            work,
            table: iomount::mount_table().unwrap(),
            lane: Box::leak(Box::new(AtomicU64::new(0))),
            served: Arc::new(AtomicU64::new(0)),
            left: Cell::new(0),
        }
    }

    fn limits(&self) -> Limits {
        Limits {
            silence: Duration::from_secs(5),
            total: Duration::from_secs(60),
            bytes: COPY_LIMIT,
            turn: Turn::take(self.lane),
        }
    }

    // The copy itself removes its file, so the work folder is read before anything else could empty it.
    fn copy(
        &self,
        limits: Limits,
        chunk: &'static [u8],
        reads: usize,
        during: impl FnMut(u64) + Send + 'static,
    ) -> Result<Vec<u8>, String> {
        self.served.store(0, Ordering::SeqCst);
        let served = Arc::clone(&self.served);
        let copied = copy_from(&self.font, &self.table, &self.work, limits, move |_| {
            Ok(Scripted {
                chunk,
                reads,
                served,
                during,
            })
        });
        self.left
            .set(std::fs::read_dir(&self.work).unwrap().count());
        copied.map(|staged| std::fs::read(staged).unwrap())
    }

    fn reads(&self) -> u64 {
        self.served.load(Ordering::SeqCst)
    }

    fn stuck(&self) -> bool {
        iomount::is_stuck(&self.mount, iomount::STUCK_TTL)
    }
}

#[test]
fn a_stream_longer_than_the_byte_limit_stops_mid_copy_and_leaves_no_file() {
    let rig = Rig::new("font-stage-bytes");
    let limits = Limits {
        bytes: 40,
        ..rig.limits()
    };
    let err = rig
        .copy(limits, b"0123456789abcdef", 200, |_| {})
        .expect_err("a file that grew past the limit must fail");
    assert_eq!(err, "that file is larger than the copy limit");
    assert_eq!(rig.reads(), 3, "the read that passes the limit is the last");
    assert_eq!(rig.left.get(), 0, "no partial copy stays");
    assert!(!rig.stuck(), "the server still answers");
}

#[test]
fn a_newer_request_ends_the_copy_in_flight_and_the_mount_stays_live() {
    let rig = Rig::new("font-stage-superseded");
    let lane = rig.lane;
    let err = rig
        .copy(rig.limits(), b"part", 200, move |read| {
            if read == 2 {
                Turn::take(lane);
            }
        })
        .expect_err("a superseded copy must stop");
    assert_eq!(err, "cancelled");
    assert_eq!(rig.reads(), 2, "nothing is read after the newer request");
    assert_eq!(rig.left.get(), 0, "no partial copy stays");
    assert!(!rig.stuck(), "a cancel says nothing about the server");
    let next = rig.copy(rig.limits(), b"part", 2, |_| {});
    assert_eq!(next.as_deref(), Ok(b"partpart".as_slice()));
}

#[test]
fn a_trickle_stops_at_the_total_limit_and_the_mount_stays_live() {
    let rig = Rig::new("font-stage-trickle");
    let limits = Limits {
        total: Duration::from_millis(100),
        ..rig.limits()
    };
    let err = rig
        .copy(limits, b"x", 200, |_| {
            std::thread::sleep(Duration::from_millis(10))
        })
        .expect_err("a trickle must not outlive the total limit");
    assert_eq!(err, TOO_SLOW);
    assert!(rig.reads() < 200, "the copy stops before the stream ends");
    assert_eq!(rig.left.get(), 0, "no partial copy stays");
    assert!(!rig.stuck(), "a slow server that answers is not stuck");
}

#[test]
fn a_slow_reader_that_answers_outlasts_the_silence_limit_and_a_silent_one_does_not() {
    let rig = Rig::new("font-stage-silence");
    let silence = Duration::from_millis(400);
    let limits = |rig: &Rig| Limits {
        silence,
        ..rig.limits()
    };
    let slow = rig.copy(limits(&rig), b"abcd", 5, |_| {
        std::thread::sleep(Duration::from_millis(120))
    });
    assert_eq!(slow.as_deref(), Ok(b"abcd".repeat(5).as_slice()));
    std::fs::remove_file(rig.work.join("staged.ttf")).unwrap();
    let (release, held) = std::sync::mpsc::channel::<()>();
    let err = rig
        .copy(limits(&rig), b"part", 3, move |read| {
            if read == 2 {
                let _ = held.recv_timeout(Duration::from_secs(10));
            }
        })
        .expect_err("a silent server must fail");
    assert!(err.ends_with("is not responding."), "{err}");
    assert!(rig.stuck(), "silence marks the mount");
    drop(release);
}
