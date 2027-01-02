use super::*;
use crate::backend::testdir::TestDir;
use std::os::unix::fs::MetadataExt;

const CHILD_ENV: &str = "FLEA_FD_TRUNC_CHILD";
const TEST_NAME: &str = "fdpass::tests::truncated_stream_descriptors_are_closed";
const ONE_TEST_PASSED: &str = "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured;";

fn assert_truncation_child_passed(test_name: &str) {
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([test_name, "--exact", "--nocapture"])
        .env(CHILD_ENV, "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    // Sample stdout: test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4 filtered out; finished in 0.00s
    let passed = stdout.lines().any(|line| line.starts_with(ONE_TEST_PASSED));
    assert!(
        output.status.success() && passed,
        "{}{}",
        stdout,
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn a_missing_truncation_child_test_is_rejected() {
    const MISSING_TEST: &str = concat!(
        "fdpass::tests::truncated_stream_descriptors_are_closed",
        "_missing"
    );
    let rejected = std::panic::catch_unwind(|| assert_truncation_child_passed(MISSING_TEST));
    assert!(rejected.is_err(), "a child that ran no tests must not pass");
}

fn inode(fd: &OwnedFd) -> (u64, u64) {
    let file = std::fs::File::from(fd.try_clone().unwrap());
    let m = file.metadata().unwrap();
    (m.dev(), m.ino())
}

#[test]
fn three_descriptors_arrive_as_the_same_files() {
    let dir = TestDir::new("fdpass-three");
    let names = ["a", "b", "c"];
    let files: Vec<OwnedFd> = names
        .iter()
        .map(|n| {
            std::fs::write(dir.join(n), n.as_bytes()).unwrap();
            OwnedFd::from(std::fs::File::open(dir.join(n)).unwrap())
        })
        .collect();
    let (left, right) = pair().unwrap();
    let raw: Vec<RawFd> = files.iter().map(|f| f.as_raw_fd()).collect();
    send(left.as_raw_fd(), &[1, 2, 3], &raw).unwrap();
    let got = recv(right.as_raw_fd()).unwrap().expect("a message");
    assert_eq!(got.payload, vec![1, 2, 3]);
    assert_eq!(got.fds.len(), 3);
    for (sent, arrived) in files.iter().zip(got.fds.iter()) {
        assert_eq!(
            inode(sent),
            inode(arrived),
            "a descriptor arrived pointing at another file"
        );
        assert_ne!(
            sent.as_raw_fd(),
            arrived.as_raw_fd(),
            "the kernel hands back new numbers"
        );
    }
}

#[test]
fn a_closed_peer_reads_as_an_orderly_end() {
    let (left, right) = pair().unwrap();
    drop(left);
    assert!(recv(right.as_raw_fd()).unwrap().is_none());
}

#[test]
fn a_plain_byte_carries_no_descriptors() {
    let (left, right) = pair().unwrap();
    send_byte(&left, b'S').unwrap();
    let got = recv(right.as_raw_fd()).unwrap().unwrap();
    assert_eq!(got.payload, b"S");
    assert!(got.fds.is_empty());
}

#[test]
fn final_reply_survives_queued_and_late_cancels() {
    let (caller, worker) = pair().unwrap();
    send_byte(&caller, b'C').unwrap();
    send(caller.as_raw_fd(), b"C", &[caller.as_raw_fd()]).unwrap();
    shutdown_and_drain(worker.as_raw_fd()).unwrap();
    assert_eq!(
        send_byte(&caller, b'C').unwrap_err().kind(),
        std::io::ErrorKind::BrokenPipe
    );
    send_byte(&worker, b'S').unwrap();
    drop(worker);
    let verdict = recv(caller.as_raw_fd()).unwrap().unwrap();
    assert_eq!(verdict.payload, b"S");
    assert!(verdict.fds.is_empty());
}

#[test]
fn truncated_stream_descriptors_are_closed() {
    // A child owns the fd count, so parallel tests cannot open or close descriptors beside it.
    if std::env::var_os(CHILD_ENV).is_none() {
        assert_truncation_child_passed(TEST_NAME);
        return;
    }
    const TRUNCATED_FDS: usize = STREAM_MAX_FDS + 1;
    #[repr(C)]
    struct OversizedControl {
        len: usize,
        level: c_int,
        kind: c_int,
        fds: [RawFd; TRUNCATED_FDS],
    }
    let (left, right) = std::os::unix::net::UnixStream::pair().unwrap();
    let file = std::fs::File::open("/dev/null").unwrap();
    let mut control = OversizedControl {
        len: CMSG_HEADER + TRUNCATED_FDS * std::mem::size_of::<RawFd>(),
        level: SOL_SOCKET,
        kind: SCM_RIGHTS,
        fds: [file.as_raw_fd(); TRUNCATED_FDS],
    };
    let mut byte = b'x';
    let mut iov = IoVec {
        base: &mut byte as *mut u8 as *mut c_void,
        len: std::mem::size_of_val(&byte),
    };
    let msg = MsgHdr {
        name: std::ptr::null_mut(),
        namelen: 0,
        iov: &mut iov,
        iovlen: 1,
        control: &mut control as *mut OversizedControl as *mut c_void,
        controllen: std::mem::size_of_val(&control),
        flags: 0,
    };
    let before = std::fs::read_dir("/proc/self/fd").unwrap().count();
    assert_eq!(
        unsafe { sendmsg(left.as_raw_fd(), &msg, MSG_NOSIGNAL) },
        iov.len as isize
    );
    let error = recv_stream(right.as_raw_fd()).expect_err("a truncated control buffer");
    let after = std::fs::read_dir("/proc/self/fd").unwrap().count();
    assert_eq!(after, before, "truncated descriptors must not leak");
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    assert!(
        error.to_string().contains("connection must close"),
        "{}",
        error
    );
}
