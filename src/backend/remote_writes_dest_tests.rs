// Deterministic tests for remote permissions, target checks off loop, and write ordering.
use super::super::*;
use super::{nfs_body, recv_done, LONG_DEADLINE, WAIT};
use crate::backend::testdir::TestDir;
use std::os::unix::fs::PermissionsExt;
use std::sync::mpsc::channel;
use std::time::Duration;

#[test]
fn remote_permissions_inspect_apply_and_batch_leave_loop_and_journal_once() {
    let remote = TestDir::new("rw-perms-r");
    let local = TestDir::new("rw-perms-l");
    let rf = remote.file("r.txt", "r");
    let lf = local.file("l.txt", "l");
    std::fs::set_permissions(&rf, std::fs::Permissions::from_mode(0o644)).unwrap();
    std::fs::set_permissions(&lf, std::fs::Permissions::from_mode(0o644)).unwrap();
    let _body = crate::backend::iomount::test_hold_body(nfs_body(remote.path()));
    let (tx, rx) = channel();
    let mut ops = Ops::new(tx);
    let (ent_tx, ent_rx) = channel();
    let (rel_tx, rel_rx) = channel();
    let mut out = Vec::new();
    crate::backend::permissions::work::inspect_with(
        &mut out,
        &mut ops,
        10,
        rf.clone(),
        LONG_DEADLINE,
        move |id, p| {
            ent_tx.send(()).unwrap();
            rel_rx.recv_timeout(WAIT).unwrap();
            crate::backend::permissions::inspect_standalone(id, p)
        },
    );
    ent_rx.recv_timeout(WAIT).expect("inspect entered");
    assert!(out.is_empty());
    let mut loc_out = Vec::new();
    let loc_line = format!(
        r#"{{"c":"permissions","op":"inspect","id":11,"path":"{}"}}"#,
        lf.display()
    );
    crate::backend::permissions::work::handle(&mut loc_out, &mut ops, &loc_line);
    assert!(String::from_utf8_lossy(&loc_out).contains(r#""id":11,"op":"inspect","ok":true"#));
    rel_tx.send(()).unwrap();
    recv_done(&mut out, &mut ops, &rx, |m| {
        matches!(m, OpMsg::PermissionsInspected { id: 10, .. })
    });
    assert_eq!(ops.permissions.held_path(11), Some(lf.clone()));
    out.clear();
    let rem_line = format!(
        r#"{{"c":"permissions","op":"inspect","id":20,"path":"{}"}}"#,
        rf.display()
    );
    crate::backend::permissions::work::handle(&mut out, &mut ops, &rem_line);
    recv_done(&mut out, &mut ops, &rx, |m| {
        matches!(m, OpMsg::PermissionsInspected { id: 20, .. })
    });
    assert_eq!(ops.permissions.held_path(20), Some(rf.clone()));
    let (a_in_tx, a_in_rx) = channel();
    let (a_rel_tx, a_rel_rx) = channel();
    out.clear();
    crate::backend::permissions::work::apply_with(
        &mut out,
        &mut ops,
        20,
        "600",
        Duration::from_millis(10),
        move |held, id, req| {
            a_in_tx.send(()).unwrap();
            a_rel_rx.recv_timeout(WAIT).unwrap();
            crate::backend::permissions::apply_reviewed(held, id, req)
        },
    );
    a_in_rx.recv_timeout(WAIT).expect("apply entered");
    assert!(out.is_empty() && ops.pending.len() == 1);
    let slow = rx.recv_timeout(WAIT).expect("slow notice");
    report_op(&mut out, &mut ops, slow);
    assert!(String::from_utf8_lossy(&out).contains(r#""t":"slow""#));
    a_rel_tx.send(()).unwrap();
    recv_done(&mut out, &mut ops, &rx, |m| {
        matches!(m, OpMsg::PermissionsApplied { .. })
    });
    assert_eq!(rf.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    let mut undo_out = Vec::new();
    do_undo(&mut undo_out, &mut ops);
    assert_eq!(rf.metadata().unwrap().permissions().mode() & 0o777, 0o644);
    let (b_in_tx, b_in_rx) = channel();
    let (b_rel_tx, b_rel_rx) = channel();
    out.clear();
    crate::backend::permissions::work::apply_batch_with(
        &mut out,
        &mut ops,
        vec![rf.to_string_lossy().into_owned()],
        vec!["600".to_string()],
        30,
        LONG_DEADLINE,
        move |items| {
            b_in_tx.send(()).unwrap();
            b_rel_rx.recv_timeout(WAIT).unwrap();
            crate::backend::permissions::apply_many(&items)
        },
    );
    b_in_rx.recv_timeout(WAIT).expect("batch entered");
    assert!(out.is_empty() && ops.pending.len() == 1);
    b_rel_tx.send(()).unwrap();
    recv_done(&mut out, &mut ops, &rx, |m| {
        matches!(m, OpMsg::PermissionsBatchDone { .. })
    });
    assert_eq!(rf.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    undo_out.clear();
    do_undo(&mut undo_out, &mut ops);
    assert_eq!(rf.metadata().unwrap().permissions().mode() & 0o777, 0o644);
}

#[test]
fn remote_transfer_link_and_pasteimage_make_zero_iomount_calls_on_loop() {
    let remote = TestDir::new("rw-dest-r");
    let local = TestDir::new("rw-dest-l");
    let src = local.file("cargo.txt", "payload");
    let _body = crate::backend::iomount::test_hold_body(nfs_body(remote.path()));
    let (tx, rx) = channel();
    let mut ops = Ops::new(tx);
    crate::backend::iomount::test_reset();
    let mut out = Vec::new();
    start_transfer_into(
        &mut out,
        &mut ops,
        "copy",
        vec![src.to_string_lossy().into_owned()],
        (remote.path().to_str().unwrap(), None),
        crate::backend::collide::Ask::parse("{}"),
    );
    assert_eq!(
        crate::backend::iomount::test_calls(),
        0,
        "remote transfer check off loop"
    );
    assert!(String::from_utf8_lossy(&out).contains(r#""t":"transferstarted""#));
    recv_done(&mut out, &mut ops, &rx, |m| {
        matches!(m, OpMsg::TransferDone { .. })
    });
    assert!(remote.join("cargo.txt").is_file() && ops.journal.len() == 1);

    crate::backend::iomount::test_reset();
    let src2 = local.file("linksrc.txt", "linkdata");
    out.clear();
    start_link_held(
        &mut out,
        &mut ops,
        "absolute",
        vec![src2.to_string_lossy().into_owned()],
        (remote.path().to_str().unwrap(), None),
        crate::backend::collide::Ask::parse("{}"),
        None,
    );
    assert_eq!(
        crate::backend::iomount::test_calls(),
        0,
        "remote link check off loop"
    );
    recv_done(&mut out, &mut ops, &rx, |m| {
        matches!(m, OpMsg::Linked { .. })
    });
    assert!(remote.join("linksrc.txt").symlink_metadata().is_ok() && ops.journal.len() == 2);

    crate::backend::iomount::test_reset();
    out.clear();
    let line = format!(
        r#"{{"c":"pasteimage","dest":"{}","name":"shot.png"}}"#,
        remote.path().display()
    );
    crate::backend::pasteimage::start_with_for_test(
        &mut out,
        &mut ops,
        crate::backend::pasteimage::Ask::parse(&line),
        || Ok(b"PNGDATA".to_vec()),
    );
    assert_eq!(
        crate::backend::iomount::test_calls(),
        0,
        "remote pasteimage check off loop"
    );
    recv_done(&mut out, &mut ops, &rx, |m| {
        matches!(m, OpMsg::Pasted { .. })
    });
    assert!(remote.join("shot.png").is_file() && ops.journal.len() == 3);
}

#[test]
fn two_writes_to_same_folder_keep_order_on_local_and_remote() {
    let local = TestDir::new("rw-ord-l");
    let (tx, rx) = channel();
    let mut ops = Ops::new(tx);
    let mut out = Vec::new();
    do_mkdir(
        &mut out,
        &mut ops,
        local.path().to_str().unwrap(),
        "first",
        None,
    );
    do_newfile(
        &mut out,
        &mut ops,
        local.path().to_str().unwrap(),
        "second.txt",
        1,
    );
    let text = String::from_utf8_lossy(&out);
    assert!(text.find(r#""t":"made""#).unwrap() < text.find(r#""op":"newFile""#).unwrap());
    let mut u1 = Vec::new();
    do_undo(&mut u1, &mut ops);
    assert!(String::from_utf8_lossy(&u1).contains(r#""op":"newfile""#));
    let mut u2 = Vec::new();
    do_undo(&mut u2, &mut ops);
    assert!(String::from_utf8_lossy(&u2).contains(r#""op":"mkdir""#));

    let remote = TestDir::new("rw-ord-r");
    let _body = crate::backend::iomount::test_hold_body(nfs_body(remote.path()));
    let f1 = local.file("one.txt", "1");
    let f2 = local.file("two.txt", "2");
    out.clear();
    for f in [&f1, &f2] {
        start_transfer_into(
            &mut out,
            &mut ops,
            "copy",
            vec![f.to_string_lossy().into_owned()],
            (remote.path().to_str().unwrap(), None),
            crate::backend::collide::Ask::parse("{}"),
        );
    }
    let mut done_ids = Vec::new();
    while done_ids.len() < 2 {
        let msg = rx.recv_timeout(WAIT).expect("transfer event");
        if let OpMsg::TransferDone { id, .. } = &msg {
            done_ids.push(*id);
        }
        report_op(&mut out, &mut ops, msg);
    }
    assert!(
        done_ids[0] < done_ids[1]
            && remote.join("one.txt").is_file()
            && remote.join("two.txt").is_file()
    );
}

// Permissions of many files asks for a thread per server, and a system out of threads must not end the loop.
#[test]
fn a_refused_thread_or_a_lost_worker_answers_every_inspection() {
    let remote = TestDir::new("rw-perms-refused");
    let file = remote.file("r.txt", "r");
    let _body = crate::backend::iomount::test_hold_body(nfs_body(remote.path()));
    for refuse in [true, false] {
        let (tx, rx) = channel();
        let mut ops = Ops::new(tx);
        ops.permissions.inspections.refuse_threads = refuse;
        let mut out = Vec::new();
        for id in 1..=3 {
            let lost = |_: usize, _: &Path| panic!("the inspection worker died");
            crate::backend::permissions::work::inspect_with(
                &mut out,
                &mut ops,
                id,
                file.clone(),
                LONG_DEADLINE,
                lost,
            );
        }
        assert!(out.is_empty() && ops.undo.inspecting());
        for id in 1..=3 {
            recv_done(
                &mut out,
                &mut ops,
                &rx,
                |m| matches!(m, OpMsg::PermissionsInspected { id: at, .. } if *at == id),
            );
        }
        let said = String::from_utf8_lossy(&out).into_owned();
        assert_eq!(said.matches(r#""op":"inspect","ok":false"#).count(), 3);
        let why = match refuse {
            true => "Could not inspect permissions: ",
            false => "stopped without answering",
        };
        assert_eq!(said.matches(why).count(), 3, "{said}");
        assert!(!ops.undo.inspecting());
    }
}
