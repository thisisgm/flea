// Deterministic tests for remote slow-write dispatch off the loop and single late journaling.
use super::*;
use crate::backend::testdir::TestDir;
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(5);
const LONG_DEADLINE: Duration = Duration::from_secs(60);

#[path = "remote_writes_dest_tests.rs"]
mod dest;

pub(super) fn nfs_body(mount: &Path) -> String {
    format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n30 1 0:45 / {} rw - nfs n:/s rw\n",
        mount.display()
    )
}

pub(super) fn recv_done<F: FnMut(&OpMsg) -> bool>(
    out: &mut Vec<u8>,
    ops: &mut Ops,
    rx: &Receiver<OpMsg>,
    mut is_done: F,
) {
    for _ in 0..8 {
        let msg = rx
            .recv_timeout(WAIT)
            .expect("worker reports through ops.tx");
        let done = is_done(&msg);
        report_op(out, ops, msg);
        if done {
            return;
        }
    }
    panic!("expected terminal OpMsg within 8 messages");
}

// The local write was asked last, so the first undo takes it back even though the remote one landed after it.
fn undo_local(ops: &mut Ops) {
    let mut out = Vec::new();
    do_undo(&mut out, ops);
    let said = String::from_utf8_lossy(&out).into_owned();
    assert!(said.contains(r#""t":"undone""#), "{said}");
}

#[test]
fn remote_mkdir_leaves_loop_immediately_and_journals_once_late() {
    let remote = TestDir::new("rw-mkdir-r");
    let local = TestDir::new("rw-mkdir-l");
    let _body = crate::backend::iomount::test_hold_body(nfs_body(remote.path()));
    let (tx, rx) = channel();
    let mut ops = Ops::new(tx);
    let (ent_tx, ent_rx) = channel();
    let (rel_tx, rel_rx) = channel();
    let dir = remote.path().to_path_buf();
    let mut out = Vec::new();
    do_mkdir_with(
        &mut out,
        &mut ops,
        remote.path().to_str().unwrap(),
        LONG_DEADLINE,
        move || {
            ent_tx.send(()).unwrap();
            rel_rx.recv_timeout(WAIT).unwrap();
            crate::backend::ops::mkdir(&dir, "late_dir")
        },
    );
    ent_rx.recv_timeout(WAIT).expect("worker entered");
    assert!(out.is_empty() && ops.pending.len() == 1);
    let mut loc_out = Vec::new();
    do_mkdir(
        &mut loc_out,
        &mut ops,
        local.path().to_str().unwrap(),
        "loc_dir",
        None,
    );
    assert!(String::from_utf8_lossy(&loc_out).contains(r#""t":"made","ok":true"#));
    let mut busy_out = Vec::new();
    do_mkdir(
        &mut busy_out,
        &mut ops,
        remote.path().to_str().unwrap(),
        "second",
        None,
    );
    assert!(String::from_utf8_lossy(&busy_out).contains("already running"));
    rel_tx.send(()).unwrap();
    recv_done(&mut out, &mut ops, &rx, |m| {
        matches!(m, OpMsg::MkdirDone { .. })
    });
    assert!(
        String::from_utf8_lossy(&out).contains(r#""t":"made","ok":true"#)
            && remote.join("late_dir").is_dir()
    );
    assert!(ops.pending.is_empty() && ops.journal.len() == 2);
    undo_local(&mut ops);
    assert!(!local.join("loc_dir").exists() && remote.join("late_dir").is_dir());
    let mut undo_out = Vec::new();
    do_undo(&mut undo_out, &mut ops);
    assert!(
        String::from_utf8_lossy(&undo_out).contains(r#""op":"mkdir","ok":true"#)
            && !remote.join("late_dir").exists()
    );
}

#[test]
fn remote_newfile_leaves_loop_immediately_and_journals_once_late() {
    let remote = TestDir::new("rw-nf-r");
    let local = TestDir::new("rw-nf-l");
    let _body = crate::backend::iomount::test_hold_body(nfs_body(remote.path()));
    let (tx, rx) = channel();
    let mut ops = Ops::new(tx);
    let (ent_tx, ent_rx) = channel();
    let (rel_tx, rel_rx) = channel();
    let dir = remote.path().to_path_buf();
    let mut out = Vec::new();
    created_request::newfile_with(
        &mut out,
        &mut ops,
        remote.path().to_str().unwrap(),
        11,
        Duration::from_millis(10),
        None,
        move || {
            ent_tx.send(()).unwrap();
            rel_rx.recv_timeout(WAIT).unwrap();
            crate::backend::menu_actions::create_file(&dir, "late.txt")
        },
    );
    ent_rx.recv_timeout(WAIT).expect("worker entered");
    assert!(out.is_empty() && ops.pending.len() == 1);
    let mut loc_out = Vec::new();
    do_newfile(
        &mut loc_out,
        &mut ops,
        local.path().to_str().unwrap(),
        "loc.txt",
        12,
    );
    assert!(String::from_utf8_lossy(&loc_out).contains(r#""op":"newFile","ok":true"#));
    let mut busy_out = Vec::new();
    do_newfile(
        &mut busy_out,
        &mut ops,
        remote.path().to_str().unwrap(),
        "other.txt",
        13,
    );
    assert!(String::from_utf8_lossy(&busy_out).contains("already running"));
    let slow = rx.recv_timeout(WAIT).expect("slow notice");
    report_op(&mut out, &mut ops, slow);
    let slow_text = String::from_utf8_lossy(&out);
    assert!(slow_text.contains(r#""t":"slow""#) && slow_text.contains(r#""op":"newfile""#));
    rel_tx.send(()).unwrap();
    recv_done(&mut out, &mut ops, &rx, |m| {
        matches!(m, OpMsg::NewFileDone { .. })
    });
    assert!(
        String::from_utf8_lossy(&out).contains(r#""id":11,"op":"newFile","ok":true"#)
            && remote.join("late.txt").is_file()
    );
    assert!(ops.pending.is_empty());
    undo_local(&mut ops);
    assert!(!local.join("loc.txt").exists() && remote.join("late.txt").is_file());
    let mut undo_out = Vec::new();
    do_undo(&mut undo_out, &mut ops);
    assert!(
        String::from_utf8_lossy(&undo_out).contains(r#""op":"newfile","ok":true"#)
            && !remote.join("late.txt").exists()
    );
}

#[test]
fn remote_bulkrename_leaves_loop_immediately_and_journals_once_late() {
    let remote = TestDir::new("rw-bulk-r");
    let local = TestDir::new("rw-bulk-l");
    let ra = remote.file("a.txt", "a");
    let rb = remote.file("b.txt", "b");
    let la = local.file("la.txt", "la");
    let _body = crate::backend::iomount::test_hold_body(nfs_body(remote.path()));
    let (tx, rx) = channel();
    let mut ops = Ops::new(tx);
    let (ent_tx, ent_rx) = channel();
    let (rel_tx, rel_rx) = channel();
    let paths = vec![
        ra.to_string_lossy().into_owned(),
        rb.to_string_lossy().into_owned(),
    ];
    let names = vec!["a2.txt".to_string(), "b2.txt".to_string()];
    let mut out = Vec::new();
    crate::backend::bulkrename::do_bulkrename_with(
        &mut out,
        &mut ops,
        vec![ra.clone(), rb.clone()],
        remote.path().to_path_buf(),
        LONG_DEADLINE,
        move || {
            ent_tx.send(()).unwrap();
            rel_rx.recv_timeout(WAIT).unwrap();
            Ok(crate::backend::bulkrename::bulk_work_for_test(paths, names))
        },
    );
    ent_rx.recv_timeout(WAIT).expect("worker entered");
    assert!(out.is_empty() && ops.pending.len() == 1);
    let mut loc_out = Vec::new();
    crate::backend::bulkrename::do_bulkrename(
        &mut loc_out,
        &mut ops,
        vec![la.to_string_lossy().into_owned()],
        vec!["la2.txt".to_string()],
    );
    assert!(
        String::from_utf8_lossy(&loc_out).contains(r#""t":"bulkrenamed""#)
            && local.join("la2.txt").is_file()
    );
    rel_tx.send(()).unwrap();
    recv_done(&mut out, &mut ops, &rx, |m| {
        matches!(m, OpMsg::BulkRenameDone { .. })
    });
    assert!(
        remote.join("a2.txt").is_file()
            && remote.join("b2.txt").is_file()
            && ops.pending.is_empty()
    );
    undo_local(&mut ops);
    assert!(la.is_file() && remote.join("a2.txt").is_file());
    let mut undo_out = Vec::new();
    do_undo(&mut undo_out, &mut ops);
    assert!(
        String::from_utf8_lossy(&undo_out).contains(r#""op":"bulkrename","ok":true"#)
            && ra.is_file()
            && rb.is_file()
    );
}

#[test]
fn remote_settags_leaves_loop_immediately_and_journals_once_late() {
    let _guard = crate::backend::tags::SEAM
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    let remote = TestDir::new("rw-tags-r");
    let local = TestDir::new("rw-tags-l");
    let rf = remote.file("r.txt", "r");
    let lf = local.file("l.txt", "l");
    let _body = crate::backend::iomount::test_hold_body(nfs_body(remote.path()));
    let (tx, rx) = channel();
    let mut ops = Ops::new(tx);
    let (ent_tx, ent_rx) = channel();
    let (rel_tx, rel_rx) = channel();
    let base = remote.path().to_path_buf();
    let rf_work = rf.clone();
    let mut out = Vec::new();
    crate::backend::tagsreq::apply_tags_with(
        &mut out,
        &mut ops,
        vec![rf.clone()],
        LONG_DEADLINE,
        move || {
            ent_tx.send(()).unwrap();
            rel_rx.recv_timeout(WAIT).unwrap();
            crate::backend::tagsreq::write_for_test(&base, vec![rf_work], "add", "Red")
        },
    );
    ent_rx.recv_timeout(WAIT).expect("worker entered");
    assert!(out.is_empty() && ops.pending.len() == 1);
    let mut loc_out = Vec::new();
    let lbase = local.path().to_path_buf();
    let lf_work = lf.clone();
    crate::backend::tagsreq::apply_tags_with(
        &mut loc_out,
        &mut ops,
        vec![lf.clone()],
        LONG_DEADLINE,
        move || crate::backend::tagsreq::write_for_test(&lbase, vec![lf_work], "add", "Blue"),
    );
    assert!(String::from_utf8_lossy(&loc_out).contains(r#""t":"settagged""#));
    rel_tx.send(()).unwrap();
    recv_done(&mut out, &mut ops, &rx, |m| {
        matches!(m, OpMsg::SetTagsDone { .. })
    });
    assert_eq!(crate::backend::tags::read(&rf).unwrap(), vec!["Red"]);
    assert!(ops.pending.is_empty());
    undo_local(&mut ops);
    assert!(crate::backend::tags::read(&lf).unwrap().is_empty());
    let mut undo_out = Vec::new();
    do_undo(&mut undo_out, &mut ops);
    assert!(String::from_utf8_lossy(&undo_out).contains(r#""op":"settags","ok":true"#));
    assert!(crate::backend::tags::read(&rf).unwrap().is_empty());
}
