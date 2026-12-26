use super::*;
use crate::backend::opsdispatch::undowork::Scope;
use crate::backend::renamework::{spawn_remote_write, RemoteWrite};
use std::os::unix::fs::PermissionsExt;

pub(super) fn mountinfo_for(mounts: &[&std::path::Path]) -> String {
    let mut body = String::from("1 0 8:1 / / rw - ext4 /dev/root rw\n");
    for (i, mount) in mounts.iter().enumerate() {
        body.push_str(&format!(
            "{} 1 0:{} / {} rw - fuse.sshfs host:/share rw\n",
            20 + i,
            50 + i,
            mount.display()
        ));
    }
    body
}

// Holds a new folder on the mount in its worker until the sender speaks.
pub(super) fn hold_mkdir(
    h: &mut Loop,
    mount: &std::path::Path,
    name: &str,
    deadline: Duration,
) -> std::sync::mpsc::Sender<()> {
    let (entered_tx, entered) = channel();
    let (release, release_rx) = channel::<()>();
    let folder = mount.to_path_buf();
    let given = name.to_string();
    let write = RemoteWrite {
        op: "mkdir",
        path: mount.display().to_string(),
        touches: Some(Scope::into_folder(mount, mount)),
        mount: mount.to_path_buf(),
        sentence: crate::backend::iomount::SLOW_MKDIR,
        deadline,
    };
    let work = move || {
        let _ = entered_tx.send(());
        let _ = release_rx.recv_timeout(EVENT_DEADLINE);
        crate::backend::ops::mkdir(&folder, &given)
    };
    let lost = || {
        Err(crate::backend::iomount::internal_failure(
            "mkdir",
            std::path::Path::new("/"),
        ))
    };
    spawn_remote_write(&mut h.ops, write, work, lost, |id, result| {
        OpMsg::MkdirDone { id, result }
    });
    entered
        .recv_timeout(EVENT_DEADLINE)
        .expect("worker entered");
    release
}

pub(super) fn drain_op(h: &mut Loop) {
    let msg = h
        ._ops
        .recv_timeout(EVENT_DEADLINE)
        .expect("remote worker reports");
    h.feed(Event::Op(msg));
}

// Lands every write on a server that is out or waits, for setups that only need the folders made.
pub(super) fn settle(h: &mut Loop) {
    while !h.ops.pending.is_empty() || h.ops.undo.waiting() {
        drain_op(h);
    }
}

#[test]
fn back_to_back_remote_writes_queue_and_run_in_order() {
    let mut h = Loop::new("remote-queue-back-to-back");
    let remote = h.dir.dir("remote");
    let file = h.dir.file("remote/item.txt", "data");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    let body = mountinfo_for(&[&remote]);

    {
        let _hold = crate::backend::iomount::test_hold_body(body);
        // 1. mkdir then newfile sent back to back without waiting for replies.
        h.request(&format!(
            r#"{{"c":"mkdir","path":"{}","name":"dir1"}}"#,
            remote.display()
        ));
        h.request(&format!(
            r#"{{"c":"newfile","path":"{}","name":"file1.txt","id":11}}"#,
            remote.display()
        ));
        assert!(
            h.said().is_empty(),
            "both remote writes must run off the loop"
        );
        assert!(h.ops.undo.waiting(), "second write waits behind first");

        drain_op(&mut h);
        let first_reply = h.said();
        assert!(
            first_reply.contains(r#""t":"made","ok":true"#),
            "{first_reply}"
        );
        assert!(!first_reply.contains("already running"), "{first_reply}");
        drain_op(&mut h);
        let second_reply = h.said();
        assert!(
            second_reply.contains(r#""id":11,"op":"newFile","ok":true"#),
            "{second_reply}"
        );
        assert!(remote.join("dir1").is_dir() && remote.join("file1.txt").is_file());

        // 2. mkdir then undo sent back to back.
        h.request(&format!(
            r#"{{"c":"mkdir","path":"{}","name":"dir2"}}"#,
            remote.display()
        ));
        h.request(r#"{"c":"undo"}"#);
        assert!(h.said().is_empty());
        drain_op(&mut h);
        let made = h.said();
        assert!(made.contains(r#""t":"made","ok":true"#), "{made}");
        assert!(
            h.ops.undo.running(),
            "queued undo starts right after mkdir lands"
        );
        drain_op(&mut h);
        let undone = h.said();
        assert!(
            undone.contains(r#""t":"undone","op":"mkdir","ok":true"#),
            "{undone}"
        );
        assert!(!remote.join("dir2").exists());

        // 3. permissions inspect + apply 755 + apply 644 sent back to back.
        h.request(&format!(
            r#"{{"c":"permissions","op":"inspect","id":21,"path":"{}"}}"#,
            file.display()
        ));
        h.request(r#"{"c":"permissions","op":"apply","id":21,"mode":"755"}"#);
        h.request(r#"{"c":"permissions","op":"apply","id":21,"mode":"644"}"#);
        assert!(h.said().is_empty());
        let mut replies = String::new();
        for _ in 0..3 {
            drain_op(&mut h);
            replies.push_str(&h.said());
        }
        assert!(replies.contains(r#""op":"inspect","ok":true"#), "{replies}");
        assert_eq!(
            replies.matches(r#""op":"apply","ok":true"#).count(),
            2,
            "{replies}"
        );
        assert!(!replies.contains("already running"), "{replies}");
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o644
        );

        // 4. Two settags sent back to back on a listed remote folder.
        h.request(&format!(
            r#"{{"c":"list","path":"{}","first":20,"hidden":false}}"#,
            remote.display()
        ));
        let mut listed = h.said();
        while !listed.contains(r#""t":"listed""#) {
            let ev =
                h.rx.recv_timeout(EVENT_DEADLINE)
                    .expect("remote list finishes");
            h.feed(ev);
            listed.push_str(&h.said());
        }
        assert!(listed.contains(r#""t":"listed""#), "{listed}");
        h.request(r#"{"c":"settags","rows":[0],"op":"add","tag":"Red"}"#);
        h.request(r#"{"c":"settags","rows":[0],"op":"add","tag":"Blue"}"#);
        assert!(h.said().is_empty());
        let mut tag_replies = String::new();
        for _ in 0..2 {
            drain_op(&mut h);
            tag_replies.push_str(&h.said());
        }
        assert!(!tag_replies.contains("already running"), "{tag_replies}");
        assert!(
            tag_replies.lines().count() == 2,
            "both settags must answer in order: {tag_replies}"
        );
    }
}

#[test]
fn queued_writes_behind_slow_remote_write_answer_busy_when_slow_fires() {
    let mut h = Loop::new("remote-queue-slow-refusal");
    let remote = h.dir.dir("remote");
    let local = h.dir.dir("local");
    h.dir.file("local/stay.txt", "ok");
    let body = mountinfo_for(&[&remote]);

    {
        let _hold = crate::backend::iomount::test_hold_body(body);
        let release = hold_mkdir(&mut h, &remote, "held", Duration::from_millis(25));

        // Queue a remote write, check local write + local list run immediately, then queue undo.
        h.request(&format!(
            r#"{{"c":"newfile","path":"{}","name":"queued.txt","id":31}}"#,
            remote.display()
        ));
        assert!(
            h.said().is_empty(),
            "queued remote write must wait before slow"
        );

        h.request(&format!(
            r#"{{"c":"mkdir","path":"{}","name":"local_now"}}"#,
            local.display()
        ));
        let local_made = h.said();
        assert!(
            local_made.contains(r#""t":"made","ok":true"#),
            "local write must never wait for remote write: {local_made}"
        );
        h.request(&format!(
            r#"{{"c":"list","path":"{}","first":20,"hidden":false}}"#,
            local.display()
        ));
        assert!(h.said().contains(r#""t":"listed""#));

        h.request(r#"{"c":"undo"}"#);
        assert!(h.said().is_empty(), "undo waits until slow fires");

        // Wait for the timer thread to emit RenameSlow and feed it.
        let slow_msg = h._ops.recv_timeout(EVENT_DEADLINE).expect("slow notice");
        assert!(matches!(slow_msg, OpMsg::RenameSlow { .. }));
        h.feed(Event::Op(slow_msg));
        let after_slow = h.said();
        assert!(after_slow.contains(r#""t":"slow""#), "{after_slow}");
        assert!(
            after_slow.contains(
                r#""id":31,"op":"newFile","ok":false,"error":"An operation is already running.""#
            ),
            "queued newfile must answer busy once slow fires: {after_slow}"
        );
        assert!(
            after_slow.contains(r#""where":"undo""#)
                && after_slow.contains("an operation is already running"),
            "queued undo must answer busy once slow fires: {after_slow}"
        );
        assert!(!h.ops.undo.waiting());

        // A further write on the same mount after slow is refused at once.
        h.request(&format!(
            r#"{{"c":"mkdir","path":"{}","name":"after_slow"}}"#,
            remote.display()
        ));
        let refused = h.said();
        assert!(
            refused.contains("an operation is already running"),
            "{refused}"
        );

        release.send(()).unwrap();
        drain_op(&mut h);
        let landed = h.said();
        assert!(landed.contains(r#""t":"made","ok":true"#), "{landed}");
        assert!(h.ops.pending.is_empty());
    }
}

#[test]
fn writes_on_other_remote_mount_never_wait_for_first_mount() {
    let mut h = Loop::new("remote-queue-other-mount");
    let m1 = h.dir.dir("m1");
    let m2 = h.dir.dir("m2");
    let body = mountinfo_for(&[&m1, &m2]);

    {
        let _hold = crate::backend::iomount::test_hold_body(body);
        let release = hold_mkdir(&mut h, &m1, "first", EVENT_DEADLINE);

        // Queue a second write on m1, then write to m2; m2 must run and finish while m1 is held.
        h.request(&format!(
            r#"{{"c":"mkdir","path":"{}","name":"second_m1"}}"#,
            m1.display()
        ));
        h.request(&format!(
            r#"{{"c":"mkdir","path":"{}","name":"fast_m2"}}"#,
            m2.display()
        ));
        drain_op(&mut h);
        let m2_reply = h.said();
        assert!(
            m2_reply.contains("fast_m2") && m2_reply.contains(r#""ok":true"#),
            "{m2_reply}"
        );
        assert!(m2.join("fast_m2").is_dir() && !m1.join("second_m1").exists());

        release.send(()).unwrap();
        drain_op(&mut h);
        let m1_first = h.said();
        assert!(
            m1_first.contains("first") && m1_first.contains(r#""ok":true"#),
            "{m1_first}"
        );
        drain_op(&mut h);
        let m1_second = h.said();
        assert!(
            m1_second.contains("second_m1") && m1_second.contains(r#""ok":true"#),
            "{m1_second}"
        );
        assert!(m1.join("first").is_dir() && m1.join("second_m1").is_dir());
    }
}

#[test]
fn stdin_eof_waits_for_queued_remote_write_to_start() {
    let mut h = Loop::new("remote-queue-eof");
    let remote = h.dir.dir("remote");
    let body = mountinfo_for(&[&remote]);

    {
        let _hold = crate::backend::iomount::test_hold_body(body);
        h.request(&format!(
            r#"{{"c":"mkdir","path":"{}","name":"one"}}"#,
            remote.display()
        ));
        h.request(&format!(
            r#"{{"c":"newfile","path":"{}","name":"two.txt","id":41}}"#,
            remote.display()
        ));
        assert!(h.feed(Event::Closed) == Control::Continue);
        let first = h._ops.recv_timeout(EVENT_DEADLINE).expect("first op");
        assert!(h.feed(Event::Op(first)) == Control::Quit);
        assert!(
            h.ops.pending.len() == 1,
            "second remote write started before quit drain"
        );
        drain_op(&mut h);
        assert!(remote.join("one").is_dir() && remote.join("two.txt").is_file());
    }
}

#[path = "run_remote_order_tests.rs"]
mod order_tests;
