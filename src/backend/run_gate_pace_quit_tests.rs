//! End-to-end B3 regression tests: quit and stdin close cap a beating remote sort so queued writes land.
use super::*;
use crate::backend::scanhold::{self, Stage};

#[test]
fn b3_quit_and_close_cap_beating_remote_sort_so_queued_trash_runs() {
    for via_closed in [false, true] {
        let mut l = Loop::new(if via_closed {
            "rungate-b3-close-beat"
        } else {
            "rungate-b3-quit-beat"
        });
        let remote = l.dir.dir("remote");
        let gone = l.dir.file("remote/a.txt", "a");
        l.dir.file("remote/b.txt", "b");
        let _body = crate::backend::iomount::test_hold_body(remote_body(&remote));
        assert!(l.request(&list(&remote)) == Control::Continue);
        let landed = l.wait(is_list);
        assert!(l.feed(landed) == Control::Continue);
        l.said();
        // Remove file first so Trash reports cleanly without moving anything into real Trash.
        std::fs::remove_file(gone).expect("remove fixture file");

        let _grace = listwork::limit::test_hold_quit_wait(Duration::from_millis(40));
        let _cap = crate::backend::iomount::test_hold_read_cap_limit(Duration::from_millis(120));
        // Sort beats every 20 ms for up to 5 s unless ReadCap stops it at 120 ms.
        let hold = scanhold::hold_beating(
            &text(&remote),
            Stage::Rows,
            Duration::from_millis(20),
            Duration::from_secs(5),
        );
        assert!(l.request(r#"{"c":"sort","by":"size","desc":true}"#) == Control::Continue);
        hold.entered
            .recv_timeout(EVENT_DEADLINE)
            .expect("remote sort entered held beating stage");
        let trash = format!(
            r#"{{"c":"trash","rows":[0],"menuId":0,"listing":{}}}"#,
            l.st.generation
        );
        assert!(l.request(&trash) == Control::Continue);

        let began = std::time::Instant::now();
        if via_closed {
            assert!(l.feed(Event::Closed) == Control::Continue);
        } else {
            assert!(l.request(r#"{"c":"quit"}"#) == Control::Continue);
        }

        let mut left = Control::Continue;
        while left == Control::Continue {
            let ev = l
                .rx
                .recv_timeout(Duration::from_secs(2))
                .expect("capped sort and queued trash must finish promptly");
            left = l.feed(ev);
        }
        assert!(
            began.elapsed() < Duration::from_millis(1500),
            "via_closed={via_closed}: beating sort ran past cap ({:?})",
            began.elapsed()
        );
        let said = l.said();
        assert!(
            said.contains(r#""where":"sort""#),
            "via_closed={via_closed}: sort should fail at cap: {said}"
        );
        assert!(
            said.contains(r#""t":"trashstarted""#),
            "via_closed={via_closed}: queued trash must run against unchanged listing: {said}"
        );
        assert!(
            !crate::backend::iomount::is_stuck(&remote, crate::backend::iomount::STUCK_TTL),
            "via_closed={via_closed}: healthy beating mount must not be marked stuck"
        );
        let done = l._ops.recv_timeout(EVENT_DEADLINE).expect("trash reports");
        assert!(matches!(done, OpMsg::Trashed { ok: 0, failed: 1, .. }));
        drop(hold);
    }
}
