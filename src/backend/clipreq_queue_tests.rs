use super::*;
use std::{
    sync::{Arc, Mutex},
    thread::ThreadId,
};

type StartEvents = Arc<Mutex<Vec<(&'static str, ThreadId)>>>;

fn record_start_event(events: &StartEvents, event: &'static str) {
    events
        .lock()
        .unwrap()
        .push((event, std::thread::current().id()));
}

fn assert_serial_starts(events: &StartEvents) -> ThreadId {
    let events = events.lock().unwrap();
    let names: Vec<_> = events.iter().map(|event| event.0).collect();
    assert_eq!(
        names,
        ["first start", "first end", "second start", "second end"]
    );
    let worker = events.first().expect("a recorded start").1;
    assert!(
        events.iter().all(|event| event.1 == worker),
        "one queue must run every start on one thread: {:?}",
        *events
    );
    worker
}

#[test]
fn sets_start_and_answer_in_request_order() {
    let queue = SetQueue::new();
    let events = StartEvents::default();
    let first_events = events.clone();
    let second_events = events.clone();
    let (replies, result) = channel();
    let (entered, running) = channel();
    let (release, proceed) = channel();
    let (second_entered, second_running) = channel();
    let result = Arc::new(Mutex::new(result));
    let second_result = result.clone();
    queue.start(replies.clone(), move || {
        record_start_event(&first_events, "first start");
        entered.send(()).unwrap();
        proceed.recv_timeout(TEST_HOLD_WATCHDOG).unwrap();
        record_start_event(&first_events, "first end");
        Ok("first".into())
    });
    running.recv_timeout(TEST_WATCHDOG).unwrap();
    queue.start(replies, move || {
        record_start_event(&second_events, "second start");
        let first_reply = second_result.lock().unwrap().try_recv().map(clip_line);
        second_entered.send(first_reply).unwrap();
        record_start_event(&second_events, "second end");
        Ok("second".into())
    });
    release.send(()).unwrap();
    let first = second_running
        .recv_timeout(TEST_WATCHDOG)
        .unwrap()
        .expect("the first set already answered before the second start");
    assert_eq!(field_str(&first, "token").as_deref(), Some("first"));
    let second = clip_line(result.lock().unwrap().recv_timeout(TEST_WATCHDOG).unwrap());
    assert_eq!(field_str(&second, "token").as_deref(), Some("second"));
    assert_serial_starts(&events);
}

#[test]
fn a_clear_waits_for_the_held_set_to_answer() {
    let queue = SetQueue::new();
    let events = StartEvents::default();
    let set_events = events.clone();
    let clear_events = events.clone();
    let (set_replies, set_result) = channel();
    let set_result = Arc::new(Mutex::new(set_result));
    let (clear_replies, clear_result) = channel();
    let (entered, running) = channel();
    let (release, proceed) = channel();
    let (ended, finished) = channel();
    let (observed, first_reply) = channel();
    queue.start(set_replies, move || {
        record_start_event(&set_events, "first start");
        entered.send(()).unwrap();
        proceed.recv_timeout(TEST_HOLD_WATCHDOG).unwrap();
        record_start_event(&set_events, "first end");
        ended.send(()).unwrap();
        Ok("held".into())
    });
    running.recv_timeout(TEST_WATCHDOG).unwrap();
    queue.clear(clear_replies, move || {
        record_start_event(&clear_events, "second start");
        observed
            .send(set_result.lock().unwrap().try_recv().map(clip_line))
            .unwrap();
        let line = clear_line("", &[], None);
        record_start_event(&clear_events, "second end");
        line
    });
    release.send(()).unwrap();
    finished.recv_timeout(TEST_WATCHDOG).unwrap();
    let clear = clip_line(clear_result.recv_timeout(TEST_WATCHDOG).unwrap());
    assert_serial_starts(&events);
    let set = first_reply
        .recv_timeout(TEST_WATCHDOG)
        .unwrap()
        .expect("the set must answer before clear starts");
    assert_eq!(field_str(&set, "token").as_deref(), Some("held"));
    assert_eq!(field_str(&clear, "op").as_deref(), Some("clear"));
}

#[test]
fn a_silent_compositor_clear_reports_the_timeout() {
    let (_dir, sock, _accepted, release, compositor) = fake_compositor("clip-clear-timeout");
    let queue = SetQueue::new();
    let (replies, result) = channel();
    queue.clear(replies, move || {
        clear_line("", &["/tmp/a.txt".into()], Some(&sock))
    });
    let line = clip_line(result.recv_timeout(TEST_HOLD_WATCHDOG).unwrap());
    release.send(()).unwrap();
    compositor.join().unwrap();
    assert!(line.contains(r#""ok":false"#), "{}", line);
    assert!(
        line.contains("the compositor timed out waiting for a message"),
        "{}",
        line
    );
}

#[test]
fn an_empty_clear_token_is_refused() {
    let queue = SetQueue::new();
    let (tx, rx) = channel();
    queue.clear(tx, || clear_line("", &[], None));
    let line = clip_line(rx.recv_timeout(TEST_WATCHDOG).expect("a clear reply"));
    assert!(line.contains(r#""ok":false"#));
    assert_eq!(field_str(&line, "op").as_deref(), Some("clear"));
}

#[test]
fn independent_set_queues_do_not_block_each_other() {
    let held_queue = SetQueue::new();
    let free_queue = SetQueue::new();
    let held_events = StartEvents::default();
    let held_first_events = held_events.clone();
    let held_second_events = held_events.clone();
    let free_events = StartEvents::default();
    let free_first_events = free_events.clone();
    let free_second_events = free_events.clone();
    let (held_reply, held_result) = channel();
    let (entered, running) = channel();
    let (release, proceed) = channel();
    held_queue.start(held_reply.clone(), move || {
        record_start_event(&held_first_events, "first start");
        entered.send(()).unwrap();
        proceed.recv_timeout(TEST_HOLD_WATCHDOG).unwrap();
        record_start_event(&held_first_events, "first end");
        Ok("held".into())
    });
    running.recv_timeout(TEST_WATCHDOG).unwrap();
    held_queue.start(held_reply, move || {
        record_start_event(&held_second_events, "second start");
        record_start_event(&held_second_events, "second end");
        Ok("held-second".into())
    });
    let (free_reply, free_result) = channel();
    free_queue.start(free_reply.clone(), move || {
        record_start_event(&free_first_events, "first start");
        record_start_event(&free_first_events, "first end");
        Ok("independent".into())
    });
    free_queue.start(free_reply, move || {
        record_start_event(&free_second_events, "second start");
        record_start_event(&free_second_events, "second end");
        Ok("independent-second".into())
    });
    let independent = free_result.recv_timeout(TEST_WATCHDOG);
    let independent_second = free_result.recv_timeout(TEST_WATCHDOG);
    release.send(()).unwrap();
    let line = clip_line(
        independent.expect("an independent queue must answer while another queue is held"),
    );
    assert_eq!(field_str(&line, "token").as_deref(), Some("independent"));
    let line = clip_line(
        independent_second
            .expect("both independent starts must finish before the held queue is released"),
    );
    assert_eq!(
        field_str(&line, "token").as_deref(),
        Some("independent-second")
    );
    held_result.recv_timeout(TEST_WATCHDOG).unwrap();
    held_result.recv_timeout(TEST_WATCHDOG).unwrap();
    assert_ne!(
        assert_serial_starts(&held_events),
        assert_serial_starts(&free_events)
    );
}

#[test]
fn a_panicking_start_is_refused_and_the_next_set_still_answers() {
    let queue = SetQueue::new();
    let (replies, result) = channel();
    queue.start(replies.clone(), || panic!("test owner start failed"));
    queue.clear(replies.clone(), || panic!("test clear failed"));
    queue.start(replies, || Ok("second".into()));
    let first = clip_line(
        result
            .recv_timeout(TEST_WATCHDOG)
            .expect("a panicking start must still answer"),
    );
    assert!(first.contains(r#""ok":false"#));
    assert_eq!(
        field_str(&first, "error").as_deref(),
        Some("the clipboard owner start panicked")
    );
    let clear = clip_line(
        result
            .recv_timeout(TEST_WATCHDOG)
            .expect("a panicking clear must still answer"),
    );
    assert_eq!(field_str(&clear, "op").as_deref(), Some("clear"));
    assert!(clear.contains(r#""ok":false"#));
    assert_eq!(
        field_str(&clear, "error").as_deref(),
        Some("the clipboard clear start panicked")
    );
    let second = clip_line(
        result
            .recv_timeout(TEST_WATCHDOG)
            .expect("the next set must still answer"),
    );
    assert!(second.contains(r#""ok":true"#));
    assert_eq!(field_str(&second, "token").as_deref(), Some("second"));
}

#[test]
fn a_stopped_set_worker_keeps_its_refusal() {
    let (sets, worker) = channel();
    drop(worker);
    let queue = SetQueue { sets };
    let (replies, result) = channel();
    queue.start(replies.clone(), || {
        panic!("a stopped worker must not start an owner")
    });
    queue.clear(replies, || panic!("a stopped worker must not clear"));
    let line = clip_line(result.recv_timeout(TEST_WATCHDOG).unwrap());
    assert!(line.contains(r#""ok":false"#));
    assert_eq!(
        field_str(&line, "error").as_deref(),
        Some("the clipboard set worker stopped")
    );
    let line = clip_line(result.recv_timeout(TEST_WATCHDOG).unwrap());
    assert_eq!(field_str(&line, "op").as_deref(), Some("clear"));
    assert!(line.contains(r#""ok":false"#));
    assert_eq!(
        field_str(&line, "error").as_deref(),
        Some("the clipboard clear worker stopped")
    );
}
