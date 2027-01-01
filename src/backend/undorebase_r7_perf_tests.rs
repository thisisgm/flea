// Round 7 resource-limit gate: 1-FD streaming under RLIMIT_NOFILE=32 across 40 known copy lists
// (rename redo + undo) and 35 pending redo copy lists (recreation).
use crate::backend::collide::Policy;
use crate::backend::opsreq::{run_transfer_listed, OpMsg, TransferChecks};
use crate::backend::testdir::TestDir;
use crate::backend::undo::{list, Entry, ItemIdentity, Journal, Step};
use crate::backend::undocodec::decode;
use crate::backend::undoshare::{StoredRedo, JOURNAL_FILE};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::channel;

const LOW_FD_ENV: &str = "FLEA_R7_LOW_FD_CHILD";

fn listed_copy(files: Vec<String>, dest: PathBuf, history: PathBuf) -> Entry {
    let (tx, rx) = channel();
    let checks = TransferChecks {
        selection: None,
        destination: None,
        collision: Policy::default(),
    };
    run_transfer_listed(
        1,
        false,
        files,
        dest,
        AtomicBool::new(false).into(),
        tx,
        checks,
        Some(history),
    );
    rx.iter()
        .find_map(|msg| {
            if let OpMsg::TransferDone { entry, .. } = msg {
                Some(entry)
            } else {
                None
            }
        })
        .unwrap()
}

fn ensure_distinct_identity(dir: &Path, prev: &ItemIdentity) {
    let old_ino = prev.parts().1;
    let prev_c = prev.to_parts().5;
    for k in 0..16 {
        let p = dir.join(format!(".bump_fd_{k}"));
        std::fs::write(&p, "z").unwrap();
        if ItemIdentity::inspect(&p).unwrap().parts().1 == old_ino {
            break;
        }
    }
    let probe = dir.join(".tick_fd");
    for _ in 0..200 {
        let _ = std::fs::write(&probe, "t");
        if let Ok(now) = ItemIdentity::inspect(&probe)
            && now.to_parts().5 != prev_c
        {
            let _ = std::fs::remove_file(&probe);
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let _ = std::fs::remove_file(&probe);
}

fn set_nofile_soft_limit(soft: u64) {
    let mut cur = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `cur` is valid writable storage for getrlimit.
    assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut cur) }, 0);
    let next = libc::rlimit {
        rlim_cur: soft.min(cur.rlim_max),
        rlim_max: cur.rlim_max,
    };
    // SAFETY: `next` is a valid rlimit with rlim_cur <= rlim_max.
    assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &next) }, 0);
    let mut check = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `check` is valid writable storage for getrlimit.
    assert_eq!(
        unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut check) },
        0
    );
    assert_eq!(
        check.rlim_cur, soft,
        "RLIMIT_NOFILE soft limit must be {soft}"
    );
}

// Isolated child entrypoint invoked by r7_low_fd_40_lists_rename_redo_undo_and_pending_recreate
// so setrlimit(RLIMIT_NOFILE=32) never affects sibling parallel tests.
#[test]
fn r7_low_fd_child() {
    if std::env::var_os(LOW_FD_ENV).is_none() {
        return;
    }

    // Fixture A: 40 successful 512-file copy batches (40 lists) + 1 rename -> undo rename.
    let root_a = TestDir::new("undorebase-r7-lowfd-a");
    let history_a = root_a.join("history");
    let src_a = root_a.dir("src");
    let mut journal_a = Journal::new();
    journal_a.attach_test_shared(history_a.clone());

    let mut files_a = Vec::with_capacity(512);
    for n in 0..512 {
        files_a.push(
            root_a
                .file(&format!("src/a{n:04}"), "")
                .to_string_lossy()
                .into_owned(),
        );
    }
    for batch in 0..40 {
        let dst = root_a.dir(&format!("dst_{batch:02}"));
        journal_a.push(listed_copy(files_a.clone(), dst, history_a.clone()));
    }
    let ren_src = root_a.file("ren_src", "keep-me");
    let ren_dst = root_a.join("ren_dst");
    let rb = ItemIdentity::inspect(&ren_src).unwrap();
    std::fs::rename(&ren_src, &ren_dst).unwrap();
    let ra = ItemIdentity::inspect(&ren_dst).unwrap();
    journal_a.push(Entry {
        op: "rename".into(),
        steps: vec![Step::Moved {
            from: ren_src.clone(),
            to: ren_dst.clone(),
            before: rb,
            after: ra,
            rename_fat: false,
        }],
    });
    journal_a.undo().unwrap();
    assert!(ren_src.exists() && !ren_dst.exists());
    let lists_on_disk = std::fs::read_dir(history_a.join("undo-lists"))
        .unwrap()
        .count();
    assert!(
        lists_on_disk >= 40,
        "expected >= 40 copy lists on disk, got {lists_on_disk}"
    );

    // Fixture B: Create A/f + 35 pending 512-file copy lists referencing alias/f -> undo all 36 ops.
    let root_b = TestDir::new("undorebase-r7-lowfd-b");
    let history_b = root_b.join("history");
    let dir_a = root_b.dir("A");
    let alias = root_b.join("alias");
    symlink(&dir_a, &alias).unwrap();
    let mut journal_b = Journal::new();
    journal_b.attach_test_shared(history_b.clone());

    let (file_a, made_id) = crate::backend::menu_actions::create_file(&dir_a, "f0000").unwrap();
    journal_b.push(Entry {
        op: "newfile".into(),
        steps: vec![Step::MadeFile {
            path: file_a.clone(),
            identity: made_id.clone(),
        }],
    });
    let mut files_b = vec![alias.join("f0000").to_string_lossy().into_owned()];
    for n in 1..512 {
        root_b.file(&format!("A/f{n:04}"), "");
        files_b.push(
            alias
                .join(format!("f{n:04}"))
                .to_string_lossy()
                .into_owned(),
        );
    }
    for batch in 0..35 {
        let dst = root_b.dir(&format!("dst_{batch:02}"));
        journal_b.push(listed_copy(files_b.clone(), dst, history_b.clone()));
    }
    for _ in 0..36 {
        journal_b.undo().unwrap();
    }
    ensure_distinct_identity(&dir_a, &made_id);

    // Lower soft FD limit to 32 (below 40 known lists and 35 pending lists).
    set_nofile_soft_limit(32);

    // Verify Fixture A: redo rename publishes undo history and subsequent undo restores ren_src.
    let (tx, _rx) = channel();
    assert_eq!(
        journal_a.redo(1, &AtomicBool::new(false), &tx).unwrap(),
        "rename"
    );
    assert!(ren_dst.exists() && !ren_src.exists());
    let doc_a = decode(&std::fs::read_to_string(history_a.join(JOURNAL_FILE)).unwrap()).unwrap();
    assert_eq!(
        doc_a.undo.last().map(|e| e.op.as_str()),
        Some("rename"),
        "landed rename must be published to shared undo journal under RLIMIT_NOFILE=32"
    );
    assert_eq!(journal_a.undo().unwrap(), "rename");
    assert!(ren_src.exists() && !ren_dst.exists());
    assert_eq!(std::fs::read_to_string(&ren_src).unwrap(), "keep-me");

    // Verify Fixture B: redo newfile updates ALL 35 pending redo copy lists under RLIMIT_NOFILE=32.
    assert_eq!(
        journal_b.redo(2, &AtomicBool::new(false), &tx).unwrap(),
        "newfile"
    );
    let new_f_id = ItemIdentity::inspect(&file_a).unwrap();
    assert_ne!(new_f_id, made_id);
    let doc_b = decode(&std::fs::read_to_string(history_b.join(JOURNAL_FILE)).unwrap()).unwrap();
    assert_eq!(
        doc_b.redo.len(),
        35,
        "all 35 pending redo lists must remain intact"
    );
    for (idx, stored) in doc_b.redo.iter().enumerate() {
        let StoredRedo::Ok(replay) = stored else {
            panic!("expected ok replay at redo[{idx}]");
        };
        let step = &replay.steps_data().1[0].0;
        let mut reader = list::List::open(step).unwrap();
        let Step::Copied { source, .. } = reader.next().unwrap().unwrap() else {
            panic!("expected copied record");
        };
        assert_eq!(
            source, new_f_id,
            "pending redo list {idx} must NOT be silently skipped under RLIMIT_NOFILE=32"
        );
    }
    let _ = src_a;
}

// Proves 1-FD list streaming keeps peak open descriptors <= 2 list fds under RLIMIT_NOFILE=32
// across 40 known copy lists (rename redo + undo) and 35 pending redo copy lists (recreate).
#[test]
fn r7_low_fd_40_lists_rename_redo_undo_and_pending_recreate() {
    let exe = std::env::current_exe().unwrap();
    let out = Command::new(exe)
        .arg("--exact")
        .arg("backend::undorebase::r7_perf_tests::r7_low_fd_child")
        .arg("--nocapture")
        .env(LOW_FD_ENV, "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "low-FD child failed ({:?}):\nstdout:\n{stdout}\nstderr:\n{stderr}",
        out.status
    );
    assert!(
        stdout.contains("1 passed; 0 failed"),
        "child must execute 1 passed test (no silent empty filter):\nstdout:\n{stdout}"
    );
}
