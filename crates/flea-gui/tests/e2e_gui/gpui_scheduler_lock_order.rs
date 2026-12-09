//! GPUI's timed block (App::shutdown at test teardown) must finish against a wake from another thread.
use super::child::run_child;

#[test]
fn timed_block_finishes_against_wakes_from_another_thread() {
    let failures: Vec<String> = [
        "gpui_scheduler_lock_order::foreground_wake_child",
        "gpui_scheduler_lock_order::background_wake_child",
    ]
    .into_iter()
    .filter_map(|child| run_child(child, |_| {}).err())
    .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

#[test]
#[ignore = "run in a child process by timed_block_finishes_against_wakes_from_another_thread"]
fn foreground_wake_child() {
    let dispatcher = gpui::TestDispatcher::new(0);
    if let Err(error) = dispatcher
        .scheduler()
        .check_timed_wait_against_foreground_wake()
    {
        panic!("{error}");
    }
}

#[test]
#[ignore = "run in a child process by timed_block_finishes_against_wakes_from_another_thread"]
fn background_wake_child() {
    let dispatcher = gpui::TestDispatcher::new(0);
    if let Err(error) = dispatcher
        .scheduler()
        .check_timed_wait_against_background_wake()
    {
        panic!("{error}");
    }
}
