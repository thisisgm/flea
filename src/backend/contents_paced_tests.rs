use super::*;
use crate::backend::iomount;

fn remote_body(path: &Path) -> String {
    format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n2 1 0:2 / {} rw - fuse.sshfs sshfs rw\n",
        path.display()
    )
}

#[test]
fn paced_remote_read_succeeds_past_silence_limit_when_items_keep_answering() {
    let dir = crate::backend::testdir::TestDir::new("contents-paced-live");
    let root = dir.path().to_path_buf();
    let _body = iomount::test_hold_body(remote_body(&root));
    let table = iomount::mount_table().unwrap();
    // 5 answers spaced 150 ms apart exceed the 450 ms silence limit while each gap stays well under it.
    let answered = iomount::call_paced_in(
        &root,
        &table,
        "window",
        Duration::from_millis(450),
        |pace| {
            for _ in 0..5 {
                assert!(!pace.stopped());
                std::thread::sleep(Duration::from_millis(150));
                pace.beat();
            }
            5usize
        },
    )
    .expect("steady answers must reset the silence clock");
    assert_eq!(answered, 5);
    assert_eq!(
        iomount::call_paced_in(&root, &table, "window", Duration::from_millis(450), |_| {
            1usize
        })
        .expect("a healthy paced mount must not be marked stuck"),
        1
    );
}

#[test]
fn paced_remote_read_fails_once_after_silence_following_first_answers() {
    let dir = crate::backend::testdir::TestDir::new("contents-paced-silent");
    let root = dir.path().to_path_buf();
    let _body = iomount::test_hold_body(remote_body(&root));
    let table = iomount::mount_table().unwrap();
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let (rel_tx, rel_rx) = std::sync::mpsc::channel::<()>();
    let stopped = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let visited = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (s2, v2) = (
        std::sync::Arc::clone(&stopped),
        std::sync::Arc::clone(&visited),
    );
    let err = iomount::call_paced_in(
        &root,
        &table,
        "window",
        Duration::from_millis(80),
        move |pace| {
            for i in 0..5 {
                if pace.stopped() {
                    s2.store(true, std::sync::atomic::Ordering::Release);
                    break;
                }
                v2.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
                if i < 2 {
                    pace.beat();
                    if i == 1 {
                        let _ = done_tx.send(());
                    }
                } else {
                    let _ = rel_rx.recv_timeout(Duration::from_secs(5));
                    if pace.stopped() {
                        s2.store(true, std::sync::atomic::Ordering::Release);
                        break;
                    }
                }
            }
            0usize
        },
    )
    .expect_err("silence after first answers must fail once");
    done_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("first two answers ran");
    assert!(err.msg.contains("is not responding."), "got: {}", err.msg);
    let ran = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let ran2 = std::sync::Arc::clone(&ran);
    let err2 = iomount::call_paced_in(
        &root,
        &table,
        "window",
        Duration::from_millis(80),
        move |_| {
            ran2.store(true, std::sync::atomic::Ordering::Release);
            0usize
        },
    )
    .expect_err("stuck mount must fail immediately");
    assert!(
        err2.msg.contains("is not responding.") && !ran.load(std::sync::atomic::Ordering::Acquire)
    );
    let _ = rel_tx.send(());
    let until = Instant::now() + Duration::from_secs(2);
    while !stopped.load(std::sync::atomic::Ordering::Acquire) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(stopped.load(std::sync::atomic::Ordering::Acquire));
    assert_eq!(visited.load(std::sync::atomic::Ordering::Acquire), 3);
}
