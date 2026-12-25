use super::*;
use crate::backend::archive::Formats;
use crate::backend::archiveenc;
use crate::backend::child::POLL_WAITS;
use crate::backend::extractindex;
use crate::backend::testdir::TestDir;
use std::sync::mpsc::channel;

fn make_zip(root: &TestDir, name: &str, entries: &[(&str, &[u8])]) -> std::path::PathBuf {
    let stage = root.join(&format!("src-{name}"));
    for (rel, data) in entries {
        let path = stage.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&path, data).unwrap();
    }
    let archive = root.join(name);
    let names: Vec<_> = std::fs::read_dir(&stage)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    let status = std::process::Command::new("bsdtar")
        .args(["-a", "-cf"])
        .arg(&archive)
        .arg("-C")
        .arg(&stage)
        .args(&names)
        .status()
        .expect("bsdtar must be installed");
    assert!(status.success(), "bsdtar failed creating {name}");
    archive
}

#[test]
fn extract_runners_wake_on_pidfd_without_polling_after_exit() {
    if crate::backend::sandboxprobe::skipped() {
        return;
    }
    let root = TestDir::new("extract-pidfd-wake");
    let archive = make_zip(&root, "tiny.zip", &[("hello.txt", b"hello")]);
    let formats = Formats::probe();
    let cancel = AtomicBool::new(false);

    POLL_WAITS.with(|c| c.set(0));
    let index = extractindex::read(&formats, &archive, None, &cancel);
    let index_waits = POLL_WAITS.with(|c| c.get());
    assert!(index.known && index.total == 1);
    assert!(
        index_waits >= 1,
        "extractindex must wait on pidfd exit, not sleep-poll (saw {index_waits})"
    );

    let mut work = Work::new(root.path(), "ext").unwrap();
    let staged = work.dir.join("out");
    std::fs::create_dir(&staged).unwrap();
    let inner = formats.extract_argv(&archive, &staged).unwrap();
    let command = Command {
        inner,
        archive: &archive,
        secret: None,
        seven: false,
    };
    POLL_WAITS.with(|c| c.set(0));
    let (failure, _) = run(command, &mut work, &cancel, Progress::new(index, false), None).unwrap();
    let run_waits = POLL_WAITS.with(|c| c.get());
    assert!(failure.is_none());
    assert!(
        run_waits >= 1,
        "extractrun must wait on pidfd exit, not sleep-poll (saw {run_waits})"
    );
    assert_eq!(std::fs::read(staged.join("hello.txt")).unwrap(), b"hello");

    if formats.has_7z() {
        let seven = root.join("tiny.7z");
        let src = root.file("seven.txt", "seven");
        let made = std::process::Command::new("7z")
            .args(["a", "-bd"])
            .arg(&seven)
            .arg(&src)
            .stdout(Stdio::null())
            .status()
            .unwrap();
        assert!(made.success());
        POLL_WAITS.with(|c| c.set(0));
        let enc = archiveenc::password_needed(&seven, &formats, &cancel);
        let enc_waits = POLL_WAITS.with(|c| c.get());
        assert_eq!(enc, Some(false));
        assert!(
            enc_waits >= 1,
            "archiveenc must wait on pidfd exit, not sleep-poll (saw {enc_waits})"
        );
    }
}

#[test]
fn wait_step_does_not_re_poll_pidfd_after_child_exit() {
    let mut child = std::process::Command::new("true")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let (done_tx, done_rx) = channel();
    let (mut exited, mut pending) = (false, 1usize);

    POLL_WAITS.with(|c| c.set(0));
    // The pipe reader has not signaled, so every step answers None; a loaded runner may need many steps to see the exit.
    let deadline = Instant::now() + Duration::from_secs(5);
    while !exited && Instant::now() < deadline {
        let step = Instant::now() + Duration::from_millis(50);
        let early = wait_step(&mut child, &mut exited, &mut pending, &done_rx, step).unwrap();
        assert!(early.is_none());
    }
    assert!(exited, "the child did not exit within 5 s");
    let waits_after_exit = POLL_WAITS.with(|c| c.get());
    assert!(waits_after_exit >= 1);

    // Once exited is true, signaling the reader wakes wait_step with zero additional pidfd polls.
    done_tx.send(()).unwrap();
    let second = wait_step(&mut child, &mut exited, &mut pending, &done_rx, Instant::now() + Duration::from_secs(5)).unwrap();
    assert!(second.unwrap().success());
    assert_eq!(pending, 0);
    assert_eq!(POLL_WAITS.with(|c| c.get()), waits_after_exit);
}
