// Round 9 list-update failure propagation tests: denied writable reopen (0400) and late write_slot
// EFBIG under RLIMIT_FSIZE preserve landed undo and valid move-only work while withholding stale
// unverified pending redos in both canonical and leading-space fallback shared modes.
use crate::backend::collide::Policy;
use crate::backend::opsreq::{run_transfer_listed, OpMsg, TransferChecks};
use crate::backend::testdir::TestDir;
use crate::backend::undo::{list, Entry, ItemIdentity, Journal, Step};
use crate::backend::undocodec::decode;
use crate::backend::undorebase::CompactPath;
use crate::backend::undoshare::{finish_redone, on_before_finish_lock, Shared, JOURNAL_FILE};
use std::ffi::OsStr;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::channel;

const LATE_FSIZE_ENV: &str = "FLEA_R9_LATE_FSIZE_CHILD";
const FSIZE_LIMIT_BYTES: u64 = 32_768;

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

fn list_path_of(entry: &Entry) -> PathBuf {
    let Step::Copied { from, .. } = &entry.steps[0] else {
        panic!("expected listed copy step");
    };
    from.clone()
}

fn read_first_list_source(step: &Step) -> ItemIdentity {
    let mut reader = list::List::open(step).unwrap();
    let Step::Copied { source, .. } = reader.next().unwrap().unwrap() else {
        panic!("expected copied list item");
    };
    source
}

fn read_last_list_item(step: &Step) -> (PathBuf, ItemIdentity, usize) {
    let mut reader = list::List::open(step).unwrap();
    let mut last = None;
    let mut count = 0usize;
    while let Some(item) = reader.next().unwrap() {
        let Step::Copied { from, source, .. } = item else {
            panic!("expected copied list item");
        };
        last = Some((from, source));
        count += 1;
    }
    let (from, source) = last.unwrap();
    (from, source, count)
}

fn ensure_distinct_identity(dir: &Path, prev: &ItemIdentity) {
    let old_ino = prev.parts().1;
    let prev_c = prev.to_parts().5;
    for k in 0..16 {
        let p = dir.join(format!(".bump_r9w_{k}"));
        std::fs::write(&p, "z").unwrap();
        if ItemIdentity::inspect(&p).unwrap().parts().1 == old_ino {
            break;
        }
    }
    let probe = dir.join(".tick_r9w");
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

fn get_fsize_limit() -> libc::rlimit {
    let mut cur = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `cur` is valid writable storage for getrlimit.
    assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_FSIZE, &mut cur) }, 0);
    cur
}

fn set_fsize_soft_limit(soft: u64, hard: u64) {
    let next = libc::rlimit {
        rlim_cur: soft.min(hard),
        rlim_max: hard,
    };
    // SAFETY: `next` is a valid rlimit with rlim_cur <= rlim_max.
    assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_FSIZE, &next) }, 0);
}

// Proves a denied writable reopen (0400) under undosharelock preserves landed undo and valid
// move-only updates while clearing/withholding the stale unverified pending redo.
#[test]
fn r9_denied_reopen_0400_withholds_stale_pending_redo() {
    for fallback in [false, true] {
        let root = TestDir::new("undorebase-r9-reopen-0400");
        let history = root.join("history");
        let dir_a = root.dir("A");
        let dst_undo = root.dir("dst_undo");
        let dst_redo = root.dir("dst_redo");
        let moved_dir = root.dir("moved");
        let alias = root.join("alias");
        symlink(&dir_a, &alias).unwrap();

        let mut journal = Journal::new();
        journal.attach_test_shared(history.clone());

        let (file_a, f0) = crate::backend::menu_actions::create_file(&dir_a, "f0000").unwrap();
        let mv_src = root.file("A/mv0000", "mv");
        let mut undo_paths = vec![mv_src.to_string_lossy().into_owned()];
        let mut redo_paths = vec![alias.join("f0000").to_string_lossy().into_owned()];
        for n in 1..600 {
            let p = root.file(&format!("A/f{n:04}"), "x");
            undo_paths.push(p.to_string_lossy().into_owned());
            redo_paths.push(
                alias
                    .join(format!("f{n:04}"))
                    .to_string_lossy()
                    .into_owned(),
            );
        }
        let known_undo_entry = listed_copy(undo_paths, dst_undo, history.clone());
        journal.push(known_undo_entry.clone());
        let copy_entry = listed_copy(redo_paths, dst_redo, history.clone());
        let list_path = list_path_of(&copy_entry);
        journal.push(copy_entry.clone());
        journal.undo().unwrap();

        if fallback {
            let jp = history.join(JOURNAL_FILE);
            let cur = std::fs::read_to_string(&jp).unwrap();
            std::fs::write(&jp, format!(" {}", cur.trim_start())).unwrap();
        }

        let mv_old = ItemIdentity::inspect(&mv_src).unwrap();
        ensure_distinct_identity(&dir_a, &mv_old);
        let mv_dst = moved_dir.join("mv0000");
        std::fs::rename(&mv_src, &mv_dst).unwrap();
        let mv_new = ItemIdentity::inspect(&mv_dst).unwrap();
        assert_ne!(mv_new, mv_old);

        std::fs::remove_file(&file_a).unwrap();
        ensure_distinct_identity(&dir_a, &f0);
        let (_, f1) = crate::backend::menu_actions::create_file(&dir_a, "f0000").unwrap();
        assert_ne!(f1, f0);

        let list_for_hook = list_path.clone();
        let _hook = on_before_finish_lock(move |_, attempt| {
            if attempt == 0 {
                std::fs::set_permissions(&list_for_hook, std::fs::Permissions::from_mode(0o400))
                    .unwrap();
            }
        });

        let shared = Shared::at(history.clone()).unwrap();
        let landed = Entry {
            op: "newfile".into(),
            steps: vec![Step::MadeFile {
                path: file_a.clone(),
                identity: f1.clone(),
            }],
        };
        let done = finish_redone(
            &shared,
            landed.clone(),
            &[(mv_old, mv_new.clone())],
            &[(CompactPath::from_path(&file_a), f0.clone(), f1)],
            &[],
            false,
        );
        drop(_hook);
        std::fs::set_permissions(&list_path, std::fs::Permissions::from_mode(0o600)).unwrap();
        done.unwrap();

        let final_doc =
            decode(&std::fs::read_to_string(history.join(JOURNAL_FILE)).unwrap()).unwrap();
        assert_eq!(
            final_doc.undo.last(),
            Some(&landed),
            "fallback={fallback}: denied 0400 reopen must preserve landed undo"
        );
        assert!(
            final_doc.redo.is_empty(),
            "fallback={fallback}: denied 0400 reopen must withhold/clear stale pending redo"
        );
        assert_eq!(
            read_first_list_source(&copy_entry.steps[0]),
            f0,
            "fallback={fallback}: unwritable 0400 manifest must remain unchanged at F0"
        );
        assert_eq!(
            read_first_list_source(&known_undo_entry.steps[0]),
            mv_new,
            "fallback={fallback}: valid known undo list must still receive moved_except update"
        );
    }
}

// Isolated child for RLIMIT_FSIZE late write_slot failure so SIG_IGN/setrlimit never affect other tests.
#[test]
fn r9_late_write_fsize_child() {
    if std::env::var_os(LATE_FSIZE_ENV).is_none() {
        return;
    }
    // SAFETY: ignoring SIGXFSZ causes writes past RLIMIT_FSIZE to return EFBIG cleanly.
    unsafe {
        libc::signal(libc::SIGXFSZ, libc::SIG_IGN);
    }
    let orig_limit = get_fsize_limit();

    for fallback in [false, true] {
        let root = TestDir::new("undorebase-r9-late-fsize");
        let history = root.join("history");
        let dir_a = root.dir("A");
        let dst_undo = root.dir("dst_undo");
        let dst_redo = root.dir("dst_redo");
        let moved_dir = root.dir("moved");
        let alias = root.join("alias");
        symlink(&dir_a, &alias).unwrap();

        let mut journal = Journal::new();
        journal.attach_test_shared(history.clone());

        let (file_a, f0) = crate::backend::menu_actions::create_file(&dir_a, "f0000").unwrap();
        let mv_src = root.file("A/mv0000", "mv");
        let mut undo_paths = vec![mv_src.to_string_lossy().into_owned()];
        let mut redo_paths = Vec::with_capacity(600);
        for n in 1..600 {
            let p = root.file(&format!("A/f{n:04}"), "x");
            undo_paths.push(p.to_string_lossy().into_owned());
            redo_paths.push(
                alias
                    .join(format!("f{n:04}"))
                    .to_string_lossy()
                    .into_owned(),
            );
        }
        // Rotate f0000 to record 600 (well past RLIMIT_FSIZE=32768) so write_slot hits EFBIG.
        redo_paths.push(alias.join("f0000").to_string_lossy().into_owned());

        let known_undo_entry = listed_copy(undo_paths, dst_undo, history.clone());
        journal.push(known_undo_entry.clone());
        let copy_entry = listed_copy(redo_paths, dst_redo, history.clone());
        let list_path = list_path_of(&copy_entry);
        assert!(
            std::fs::metadata(&list_path).unwrap().len() > FSIZE_LIMIT_BYTES * 2,
            "600-record manifest must extend well past RLIMIT_FSIZE"
        );
        let (last_from, last_src, count) = read_last_list_item(&copy_entry.steps[0]);
        assert_eq!(count, 600);
        assert_eq!(last_from.file_name(), Some(OsStr::new("f0000")));
        assert_eq!(last_src, f0);

        journal.push(copy_entry.clone());
        journal.undo().unwrap();

        if fallback {
            let jp = history.join(JOURNAL_FILE);
            let cur = std::fs::read_to_string(&jp).unwrap();
            std::fs::write(&jp, format!(" {}", cur.trim_start())).unwrap();
        }

        let mv_old = ItemIdentity::inspect(&mv_src).unwrap();
        ensure_distinct_identity(&dir_a, &mv_old);
        let mv_dst = moved_dir.join("mv0000");
        std::fs::rename(&mv_src, &mv_dst).unwrap();
        let mv_new = ItemIdentity::inspect(&mv_dst).unwrap();
        assert_ne!(mv_new, mv_old);

        std::fs::remove_file(&file_a).unwrap();
        ensure_distinct_identity(&dir_a, &f0);
        let (_, f1) = crate::backend::menu_actions::create_file(&dir_a, "f0000").unwrap();
        assert_ne!(f1, f0);

        let hard = orig_limit.rlim_max;
        let _hook = on_before_finish_lock(move |_, attempt| {
            if attempt == 0 {
                set_fsize_soft_limit(FSIZE_LIMIT_BYTES, hard);
            }
        });

        let shared = Shared::at(history.clone()).unwrap();
        let landed = Entry {
            op: "newfile".into(),
            steps: vec![Step::MadeFile {
                path: file_a.clone(),
                identity: f1.clone(),
            }],
        };
        let done = finish_redone(
            &shared,
            landed.clone(),
            &[(mv_old, mv_new.clone())],
            &[(CompactPath::from_path(&file_a), f0.clone(), f1)],
            &[],
            false,
        );
        drop(_hook);
        set_fsize_soft_limit(orig_limit.rlim_cur, orig_limit.rlim_max);
        done.unwrap();

        let final_doc =
            decode(&std::fs::read_to_string(history.join(JOURNAL_FILE)).unwrap()).unwrap();
        assert_eq!(
            final_doc.undo.last(),
            Some(&landed),
            "fallback={fallback}: late EFBIG write failure must preserve landed undo"
        );
        assert!(
            final_doc.redo.is_empty(),
            "fallback={fallback}: late EFBIG write failure must withhold/clear stale pending redo"
        );
        let (_, after_src, _) = read_last_list_item(&copy_entry.steps[0]);
        assert_eq!(
            after_src, f0,
            "fallback={fallback}: record 600 write must have failed with EFBIG leaving F0"
        );
        assert_eq!(
            read_first_list_source(&known_undo_entry.steps[0]),
            mv_new,
            "fallback={fallback}: valid known undo list record 1 (<32 KiB) must still get moved_except"
        );
    }
}

// Proves a late write_slot EFBIG failure under RLIMIT_FSIZE=32768 preserves landed undo while
// withholding/clearing the stale unverified pending redo in both canonical and fallback modes.
#[test]
fn r9_late_write_fsize_withholds_stale_pending_redo() {
    let exe = std::env::current_exe().unwrap();
    let out = Command::new(exe)
        .arg("--exact")
        .arg("backend::undorebase::r9_write_tests::r9_late_write_fsize_child")
        .arg("--test-threads=1")
        .arg("--nocapture")
        .env(LATE_FSIZE_ENV, "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "late-fsize child failed ({:?}):\nstdout:\n{stdout}\nstderr:\n{stderr}",
        out.status
    );
    assert!(
        stdout.contains("1 passed; 0 failed"),
        "child must execute 1 passed test (no silent empty filter):\nstdout:\n{stdout}"
    );
}
