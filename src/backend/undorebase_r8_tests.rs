// Round 8 resource-limit gate: reusing ListHold(File) dirfd lets journal.redo publish undo history
// and rebase pending copy lists with exactly 3 free fd slots remaining under RLIMIT_NOFILE=32.
use crate::backend::collide::Policy;
use crate::backend::opsreq::{run_transfer_listed, OpMsg, TransferChecks};
use crate::backend::testdir::TestDir;
use crate::backend::undo::{list, Entry, ItemIdentity, Journal, Step};
use crate::backend::undocodec::decode;
use crate::backend::undoshare::{StoredRedo, JOURNAL_FILE};
use std::fs::File;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::channel;

const EXACT_THREE_FD_ENV: &str = "FLEA_R8_EXACT_THREE_FD_CHILD";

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

fn read_first_list_source(step: &Step) -> ItemIdentity {
    let mut reader = list::List::open(step).unwrap();
    let Step::Copied { source, .. } = reader.next().unwrap().unwrap() else {
        panic!("expected copied list item");
    };
    source
}

fn ensure_distinct_identity(dir: &Path, prev: &ItemIdentity) {
    let old_ino = prev.parts().1;
    let prev_c = prev.to_parts().5;
    for k in 0..16 {
        let p = dir.join(format!(".bump_r8fd_{k}"));
        std::fs::write(&p, "z").unwrap();
        if ItemIdentity::inspect(&p).unwrap().parts().1 == old_ino {
            break;
        }
    }
    let probe = dir.join(".tick_r8fd");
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
    assert_eq!(check.rlim_cur, soft, "RLIMIT_NOFILE must be {soft}");
}

// Isolated child for exact-3-free-fd-slot verification so setrlimit never affects parallel tests.
#[test]
fn r8_exact_three_free_fds_child() {
    if std::env::var_os(EXACT_THREE_FD_ENV).is_none() {
        return;
    }
    let root = TestDir::new("undorebase-r8-three-fds");
    let history = root.join("history");
    let dir_a = root.dir("A");
    let dst = root.dir("dst");
    let alias = root.join("alias");
    symlink(&dir_a, &alias).unwrap();

    let mut journal_b = Journal::new();
    journal_b.attach_test_shared(history.clone());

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
        root.file(&format!("A/f{n:04}"), "");
        files_b.push(
            alias
                .join(format!("f{n:04}"))
                .to_string_lossy()
                .into_owned(),
        );
    }
    journal_b.push(listed_copy(files_b, dst, history.clone()));
    journal_b.undo().unwrap();
    journal_b.undo().unwrap();
    assert!(!file_a.exists());
    ensure_distinct_identity(&dir_a, &made_id);

    // Lower soft RLIMIT_NOFILE to 32 and hold read-only fillers until exactly 3 free fd slots remain.
    set_nofile_soft_limit(32);
    let mut fillers: Vec<File> = Vec::new();
    loop {
        match File::open("/dev/null") {
            Ok(f) => fillers.push(f),
            Err(e) if e.raw_os_error() == Some(libc::EMFILE) => break,
            Err(e) => panic!("unexpected open(/dev/null) error: {e}"),
        }
    }
    assert!(
        fillers.len() >= 3,
        "need at least 3 free fds under RLIMIT_NOFILE=32, got {}",
        fillers.len()
    );
    for _ in 0..3 {
        fillers.pop();
    }

    let (tx, _rx) = channel();
    assert_eq!(
        journal_b.redo(1, &AtomicBool::new(false), &tx).unwrap(),
        "newfile"
    );
    assert!(file_a.exists());

    // Release fillers to inspect journal, then verify undo entry was published and restores state.
    drop(fillers);
    let new_f_id = ItemIdentity::inspect(&file_a).unwrap();
    assert_ne!(new_f_id, made_id);
    let doc = decode(&std::fs::read_to_string(history.join(JOURNAL_FILE)).unwrap()).unwrap();
    assert_eq!(
        doc.undo.last().map(|e| e.op.as_str()),
        Some("newfile"),
        "landed redo undo entry must NOT be lost with exactly 3 free fd slots"
    );
    assert_eq!(doc.redo.len(), 1, "pending copy list redo must remain");
    let StoredRedo::Ok(replay) = &doc.redo[0] else {
        panic!("expected ok replay");
    };
    assert_eq!(
        read_first_list_source(&replay.steps_data().1[0].0),
        new_f_id
    );

    assert_eq!(journal_b.undo().unwrap(), "newfile");
    assert!(
        !file_a.exists(),
        "undoing the landed redo must restore original state"
    );
}

// Proves reusing ListHold(File) lets journal.redo publish undo history and update pending copy lists
// with exactly 3 free fd slots remaining under RLIMIT_NOFILE=32.
#[test]
fn r8_exact_three_free_fds_redo_publishes_undo_and_restores() {
    let exe = std::env::current_exe().unwrap();
    let out = Command::new(exe)
        .arg("--exact")
        .arg("backend::undorebase::r8_tests::r8_exact_three_free_fds_child")
        .arg("--test-threads=1")
        .arg("--nocapture")
        .env(EXACT_THREE_FD_ENV, "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "exact-3-fd child failed ({:?}):\nstdout:\n{stdout}\nstderr:\n{stderr}",
        out.status
    );
    assert!(
        stdout.contains("1 passed; 0 failed"),
        "child must execute 1 passed test (no silent empty filter):\nstdout:\n{stdout}"
    );
}
