//! A read the follower took while another writer moved the window's stamp is taken again, with no event to prompt it.
use super::watch_tests::{has_keys, FIRST, SECOND};
use super::*;
use crate::dirwake::tests::scratch;
use crate::window::user_keys_tests::mount_with;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

#[gpui::test]
fn a_read_overtaken_by_a_save_is_read_again_with_no_further_event(cx: &mut gpui::TestAppContext) {
    let fixture = scratch("user-keys-overtaken");
    let path = fixture.path().join("keys.toml");
    std::fs::write(&path, FIRST).unwrap();
    let reads = Arc::new(AtomicUsize::new(0));
    // The one event this test sends is the last the follower ever gets.
    let (event, events) = async_channel::bounded::<()>(1);
    let counted = reads.clone();
    let (shell, cx) = mount_with(cx, path.clone(), move |shell, window, cx| {
        let start = move |path: &Path| (watch(path).0, events);
        shell.follow_user_keys_with(window, cx, start, move |path, last| {
            counted.fetch_add(1, Ordering::SeqCst);
            (true, read(path, last))
        });
    });
    assert!(shell.read_with(cx, |shell, _| has_keys(shell, FIRST)));
    assert_eq!(reads.load(Ordering::SeqCst), 1);
    // An outside edit, and its event.
    std::fs::write(&path, SECOND).unwrap();
    event.try_send(()).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while reads.load(Ordering::SeqCst) < 2 {
        assert!(
            std::time::Instant::now() < deadline,
            "the follower never read the edit"
        );
        if !cx.executor().tick() {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    // The read is back and not yet applied when a save of this window's own moves the stamp, as `save_keys` does.
    shell.update(cx, |shell, _| {
        assert!(has_keys(shell, FIRST));
        shell.user_keys.stamp = Some(Stamp::Retry);
    });
    cx.run_until_parked();
    // That read is stale and dropped. The follower once went back to waiting for an event that had already been
    // spent, and showed the old keys until some later edit; now it reads again from the new stamp.
    assert_eq!(reads.load(Ordering::SeqCst), 3);
    assert!(shell.read_with(cx, |shell, _| has_keys(shell, SECOND)));
}

// A file too large to read stays so until it changes, and its stamp says when: an idle window is not woken for it.
#[gpui::test]
fn an_oversized_file_is_read_once_and_then_left_alone(cx: &mut gpui::TestAppContext) {
    let fixture = scratch("user-keys-oversized");
    let path = fixture.path().join("keys.toml");
    std::fs::write(&path, vec![b'x'; user::MAX_BYTES + 1]).unwrap();
    let reads = Arc::new(AtomicUsize::new(0));
    let changed = Arc::new(AtomicUsize::new(0));
    let (counted, applied) = (reads.clone(), changed.clone());
    let (shell, cx) = mount_with(cx, path.clone(), move |shell, window, cx| {
        shell.follow_user_keys_with(window, cx, watch, move |path, last| {
            counted.fetch_add(1, Ordering::SeqCst);
            let read = read(path, last);
            applied.fetch_add(usize::from(read.is_some()), Ordering::SeqCst);
            (true, read)
        });
    });
    let stamped = |shell: &Shell| matches!(shell.user_keys.stamp, Some(Stamp::File { .. }));
    assert!(shell.read_with(cx, |shell, _| stamped(shell)));
    assert!(shell.read_with(cx, |shell, _| shell.user_keys.seen.is_none()));
    let (read_once, applied_once) = (reads.load(Ordering::SeqCst), changed.load(Ordering::SeqCst));
    assert_eq!(applied_once, 1);
    // Ten poll periods pass with no change on disk: nothing is read and no window is told anything.
    for _ in 0..10 {
        cx.executor().advance_clock(FALLBACK_POLL);
        cx.run_until_parked();
    }
    // One stray wake from the real watch would still find the stamp it knows and tell nobody.
    assert!(reads.load(Ordering::SeqCst) <= read_once + 1);
    assert_eq!(changed.load(Ordering::SeqCst), applied_once);
    // Made small again, it loads on its event like any edit.
    std::fs::write(&path, FIRST).unwrap();
    crate::window::user_keys_tests::await_keys(|| {
        cx.run_until_parked();
        shell.read_with(cx, |shell, _| has_keys(shell, FIRST))
    });
}
