use super::*;
use std::io::Write;
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};

#[test]
fn clean_exit_retries_closed_replies_and_failed_sends_but_crashes_retire() {
    let dir = TestDir::new("worker-idle-link");
    let input = dir.file("clip.mp4", "video");
    for (receive_before_exit, status) in [(false, "0"), (true, "0"), (true, "7")] {
        let output = dir.file("out.png", "");
        let (mine, theirs) = fdpass::pair().unwrap();
        let mut child = Command::new("sh")
            .args(["-c", "read unused; exit \"$1\"", "worker", status])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let gate = child.stdin.take().unwrap();
        let responder = if receive_before_exit {
            Some(std::thread::spawn(move || {
                let request = fdpass::recv(theirs.as_raw_fd()).unwrap().unwrap();
                let mut file = std::fs::File::from(request.fds.into_iter().nth(1).unwrap());
                file.write_all(b"partial thumbnail").unwrap();
                drop(theirs);
                drop(gate);
            }))
        } else {
            drop(theirs);
            drop(gate);
            None
        };
        let spawns = Arc::new(AtomicUsize::new(0));
        let launched = spawns.clone();
        let link = WorkerLink {
            state: Arc::new(Mutex::new(State::Running {
                jailed: dummy_jailed(child),
                requests: Arc::new(mine),
            })),
            image: crate::backend::imgthumb::link::ImageWorkerLink::disabled(),
            spawner: Some(Box::new(move || {
                launched.fetch_add(1, Ordering::Relaxed);
                let (mine, theirs) = fdpass::pair().unwrap();
                let child = Command::new("true").spawn().unwrap();
                std::thread::spawn(move || {
                    let request = fdpass::recv(theirs.as_raw_fd()).unwrap().unwrap();
                    let mut fds = request.fds.into_iter();
                    let mut file = std::fs::File::from(fds.nth(1).unwrap());
                    file.write_all(b"PNG").unwrap();
                    fdpass::send_byte(&fds.next().unwrap(), SUCCEEDED).unwrap();
                });
                Ok((dummy_jailed(child), mine))
            })),
        };
        let result = link.uncancelled(&input, &output, THUMB_SIZE, false, HUNG);
        if let Some(responder) = responder {
            responder.join().unwrap();
        }
        if status == "0" {
            assert!(matches!(result, Some(Ran::Succeeded)));
            assert_eq!(spawns.load(Ordering::Relaxed), 1);
            assert_eq!(std::fs::read(output).unwrap(), b"PNG");
            if let State::Running { jailed, .. } = &mut *link.state.lock().unwrap() {
                assert!(jailed.child.wait().unwrap().success());
            }
        } else {
            assert!(result.is_none());
            assert_eq!(spawns.load(Ordering::Relaxed), 0);
            assert!(!link.may_accept());
        }
    }
}

#[test]
fn two_consecutive_clean_exits_fall_back_once_without_retiring_worker() {
    let dir = TestDir::new("worker-double-idle");
    let input = dir.file("clip.mp4", "video");
    for (first_receives, second_receives) in
        [(false, false), (true, true), (false, true), (true, false)]
    {
        let output = dir.file("out.png", "");
        let (mine, theirs) = fdpass::pair().unwrap();
        let mut first_child = Command::new("sh")
            .args(["-c", "read unused; exit 0", "worker"])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let first_gate = first_child.stdin.take().unwrap();
        let first_responder = if first_receives {
            Some(std::thread::spawn(move || {
                let request = fdpass::recv(theirs.as_raw_fd()).unwrap().unwrap();
                let mut file = std::fs::File::from(request.fds.into_iter().nth(1).unwrap());
                file.write_all(b"partial-1").unwrap();
                drop(theirs);
                drop(first_gate);
            }))
        } else {
            drop(theirs);
            drop(first_gate);
            None
        };
        let spawns = Arc::new(AtomicUsize::new(0));
        let launched = spawns.clone();
        let link = WorkerLink {
            state: Arc::new(Mutex::new(State::Running {
                jailed: dummy_jailed(first_child),
                requests: Arc::new(mine),
            })),
            image: crate::backend::imgthumb::link::ImageWorkerLink::disabled(),
            spawner: Some(Box::new(move || {
                let n = launched.fetch_add(1, Ordering::Relaxed);
                let (mine, theirs) = fdpass::pair().unwrap();
                if n == 0 {
                    let mut child = Command::new("sh")
                        .args(["-c", "read unused; exit 0", "worker"])
                        .stdin(Stdio::piped())
                        .spawn()
                        .unwrap();
                    let gate = child.stdin.take().unwrap();
                    if second_receives {
                        std::thread::spawn(move || {
                            let request = fdpass::recv(theirs.as_raw_fd()).unwrap().unwrap();
                            let mut file =
                                std::fs::File::from(request.fds.into_iter().nth(1).unwrap());
                            file.write_all(b"partial-2").unwrap();
                            drop(theirs);
                            drop(gate);
                        });
                    } else {
                        drop(theirs);
                        drop(gate);
                    }
                    return Ok((dummy_jailed(child), mine));
                }
                let child = Command::new("true").spawn().unwrap();
                std::thread::spawn(move || {
                    let request = fdpass::recv(theirs.as_raw_fd()).unwrap().unwrap();
                    let mut fds = request.fds.into_iter();
                    let mut file = std::fs::File::from(fds.nth(1).unwrap());
                    file.write_all(b"PNG").unwrap();
                    fdpass::send_byte(&fds.next().unwrap(), SUCCEEDED).unwrap();
                });
                Ok((dummy_jailed(child), mine))
            })),
        };
        let first = link.uncancelled(&input, &output, THUMB_SIZE, false, HUNG);
        if let Some(responder) = first_responder {
            responder.join().unwrap();
        }
        assert!(first.is_none());
        assert_eq!(spawns.load(Ordering::Relaxed), 1);
        assert!(link.may_accept());

        let next_out = dir.file("next.png", "");
        let second = link.uncancelled(&input, &next_out, THUMB_SIZE, false, HUNG);
        assert!(matches!(second, Some(Ran::Succeeded)));
        assert_eq!(spawns.load(Ordering::Relaxed), 2);
        assert_eq!(std::fs::read(next_out).unwrap(), b"PNG");
        if let State::Running { jailed, .. } = &mut *link.state.lock().unwrap() {
            assert!(jailed.child.wait().unwrap().success());
        };
    }
}
