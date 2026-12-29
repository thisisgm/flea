use super::*;
use crate::backend::testdir::TestDir;
use std::cell::RefCell;
use std::io;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;

// Serves one chunk per read and counts them, with a hook that runs inside each read.
struct Scripted<F> {
    chunk: &'static [u8],
    reads: usize,
    served: Arc<AtomicU64>,
    during: F,
    done: Sender<()>,
}

impl<F> Drop for Scripted<F> {
    fn drop(&mut self) {
        let _ = self.done.send(());
    }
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
    other_mounts: [PathBuf; 2],
    work: PathBuf,
    table: Arc<MountTable>,
    readers: &'static Readers,
    prior_readers: Option<&'static Readers>,
    lane: &'static AtomicU64,
    served: Arc<AtomicU64>,
    finished: RefCell<Option<Receiver<()>>>,
}

impl Rig {
    fn new(name: &str) -> Rig {
        let d = TestDir::new(name);
        let (mount, work) = (d.dir("remote"), d.dir("work"));
        let other_mounts = [d.dir("remote-b"), d.dir("remote-c")];
        let _held = iomount::test_hold_body(format!(
            "1 0 8:1 / / rw - ext4 /dev/a rw\n\
             2 1 0:2 / {} rw - fuse.sshfs sshfs rw\n\
             3 1 0:3 / {} rw - fuse.sshfs sshfs rw\n\
             4 1 0:4 / {} rw - fuse.sshfs sshfs rw\n",
            mount.display(),
            other_mounts[0].display(),
            other_mounts[1].display(),
        ));
        let table = iomount::mount_table().unwrap();
        // A cancelled iomount worker can outlive its Rig, just as it can outlive the lane.
        let readers: &'static Readers =
            Box::leak(Box::new(Mutex::new([const { None }; MAX_REMOTE_READERS])));
        let prior_readers = TEST_READERS.with(|slot| slot.replace(Some(readers)));
        Rig {
            _d: d,
            font: mount.join("Slow.ttf"),
            mount,
            other_mounts,
            work,
            table,
            readers,
            prior_readers,
            lane: Box::leak(Box::new(AtomicU64::new(0))),
            served: Arc::new(AtomicU64::new(0)),
            finished: RefCell::new(None),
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

    fn copy(
        &self,
        limits: Limits,
        chunk: &'static [u8],
        reads: usize,
        during: impl FnMut(u64) + Send + 'static,
    ) -> Result<Vec<u8>, String> {
        self.served.store(0, Ordering::SeqCst);
        let served = Arc::clone(&self.served);
        let (done, finished) = mpsc::channel();
        *self.finished.borrow_mut() = Some(finished);
        let copied = copy_from(
            &self.font,
            &self.table,
            &self.work,
            limits,
            move |_| {
                Ok(Scripted {
                    chunk,
                    reads,
                    served,
                    during,
                    done,
                })
            },
            |_, _| Ok(()),
        );
        copied.map(|staged| std::fs::read(staged).unwrap())
    }

    fn wait_for_reader(&self) {
        self.finished
            .take()
            .unwrap()
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
    }

    fn left(&self) -> usize {
        fs::read_dir(&self.work).unwrap().count()
    }

    fn reads(&self) -> u64 {
        self.served.load(Ordering::SeqCst)
    }

    fn stuck(&self) -> bool {
        iomount::is_stuck(&self.mount, iomount::STUCK_TTL)
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        TEST_READERS.with(|slot| slot.set(self.prior_readers));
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
    assert_eq!(rig.left(), 0, "no partial copy stays");
    assert!(!rig.stuck(), "the server still answers");
}

#[test]
fn a_newer_request_ends_the_copy_in_flight_and_the_mount_stays_live() {
    let rig = Rig::new("font-stage-superseded");
    let lane = rig.lane;
    let (release, held) = mpsc::channel::<()>();
    let err = rig
        .copy(rig.limits(), b"part", 200, move |read| {
            if read == 2 {
                Turn::take(lane);
                let _ = held.recv_timeout(Duration::from_secs(10));
            }
        })
        .expect_err("a superseded copy must stop");
    assert_eq!(err, "cancelled");
    assert!(matches!(
        rig.finished.borrow().as_ref().unwrap().try_recv(),
        Err(mpsc::TryRecvError::Empty)
    ));
    drop(release);
    rig.wait_for_reader();
    assert_eq!(rig.reads(), 2, "nothing is read after the newer request");
    assert_eq!(rig.left(), 0, "no partial copy stays");
    assert!(!rig.stuck(), "a cancel says nothing about the server");
    let next = rig.copy(rig.limits(), b"part", 2, |_| {});
    assert_eq!(next.as_deref(), Ok(b"partpart".as_slice()));
}

#[test]
fn superseded_remote_opens_hold_mount_and_global_slots_until_they_return() {
    let rig = Rig::new("font-stage-reader-slots");
    let hold_open = |font: &Path| {
        let (release, held) = mpsc::channel::<()>();
        let lane = rig.lane;
        let result = copy_from(
            font,
            &rig.table,
            &rig.work,
            rig.limits(),
            move |_| {
                Turn::take(lane);
                let _ = held.recv();
                Ok(io::empty())
            },
            |_, _| Ok(()),
        );
        assert_eq!(result, Err("cancelled".to_owned()));
        release
    };
    let read = |path: &Path| {
        super::super::read_on_mount(path, &rig.table, Turn::take(rig.lane), || Ok(()))
    };
    let wait_for_slots = |expected| {
        let deadline = Instant::now() + Duration::from_secs(5);
        while rig.readers.lock().unwrap().iter().flatten().count() != expected {
            assert!(Instant::now() < deadline, "returned opens free their slots");
            std::thread::yield_now();
        }
    };

    let mut first: Vec<_> = (0..MAX_READERS_PER_MOUNT)
        .map(|i| hold_open(&rig.mount.join(format!("{i}.ttf"))))
        .collect();
    let second_font = rig.other_mounts[0].join("Other.ttf");
    let third_font = rig.other_mounts[1].join("Third.ttf");
    let local_font = rig.work.join("Local.ttf");
    // A local alias into the full mount still takes that mount's quota.
    let alias = rig.work.join("Alias.ttf");
    std::os::unix::fs::symlink(&rig.font, &alias).unwrap();
    assert_eq!(read(&alias), Err(READERS_BUSY.to_owned()));
    assert!(!rig.stuck(), "capacity is not a mount timeout");
    assert_eq!(read(&second_font), Ok(()), "another share can still read");
    assert_eq!(read(&local_font), Ok(()));

    let second: Vec<_> = (0..MAX_READERS_PER_MOUNT)
        .map(|_| hold_open(&second_font))
        .collect();
    assert_eq!(
        read(&third_font),
        Err(READERS_BUSY.to_owned()),
        "both mounts fill the global slots"
    );
    assert_eq!(read(&local_font), Ok(()), "local reads take no slot");
    drop(first.pop());
    wait_for_slots(MAX_REMOTE_READERS - 1);
    assert_eq!(read(&rig.font), Ok(()));
    assert_eq!(read(&third_font), Ok(()));
    drop((first, second));
    wait_for_slots(0);
    assert!(
        !rig.work.join("staged.ttf").exists(),
        "abandoned opens never stage a file"
    );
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
    rig.wait_for_reader();
    assert!(rig.reads() < 200, "the copy stops before the stream ends");
    assert_eq!(rig.left(), 0, "no partial copy stays");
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

#[test]
fn staging_refuses_a_replacement_before_opening_the_copy() {
    let rig = Rig::new("font-stage-replaced");
    fs::write(&rig.font, b"first font").unwrap();
    let expected = fs::metadata(&rig.font).unwrap();
    let other = rig.mount.join("other.ttf");
    fs::write(&other, b"other font").unwrap();
    fs::rename(other, &rig.font).unwrap();

    let result = copy(
        &rig.font,
        &expected,
        &rig.table,
        &rig.work,
        Turn::take(rig.lane),
    );
    assert_eq!(result, Err(CHANGED_FONT.to_owned()));
    assert_eq!(rig.left(), 0);
}

#[test]
fn a_fresh_rig_works_while_all_production_reader_slots_are_held() {
    const CHILD: &str = "FLEA_TEST_FULL_FONT_READER_TABLE";
    // The render tests also use the production table, so fill it in a separate process.
    if std::env::var_os(CHILD).is_some() {
        let _held: Vec<_> = (0..MAX_REMOTE_READERS)
            .map(|i| {
                ReaderSlot::claim(&REMOTE_READERS, PathBuf::from(format!("/mount-{i}"))).unwrap()
            })
            .collect();
        staging_refuses_a_replacement_before_opening_the_copy();
        return;
    }
    let (_, module) = module_path!().split_once("::").unwrap();
    let test = format!("{module}::a_fresh_rig_works_while_all_production_reader_slots_are_held");
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &test, "--nocapture"])
        .env(CHILD, "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success() && stdout.contains("1 passed; 0 failed"), "{stdout}{stderr}");
}

#[test]
fn staging_rechecks_the_open_source_after_copying_and_removes_the_output() {
    let rig = Rig::new("font-stage-edited");
    fs::write(&rig.font, b"first font").unwrap();
    let expected = fs::metadata(&rig.font).unwrap();
    let path = rig.font.clone();
    let result = copy_from(
        &rig.font,
        &rig.table,
        &rig.work,
        rig.limits(),
        |source| open_font(source).map(|(reader, _)| reader),
        move |reader, writer| {
            assert_eq!(writer.metadata().unwrap().len(), expected.len());
            fs::write(path, b"longer second font").unwrap();
            verify_copy(reader, writer, &expected)
        },
    );
    assert_eq!(result, Err(CHANGED_FONT.to_owned()));
    assert_eq!(rig.left(), 0);
}
