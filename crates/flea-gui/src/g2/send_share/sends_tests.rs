//! A send nobody is left to hear about ends with its window, its helpers included.
use super::*;
use std::time::{Duration, Instant};

fn within(limit: Duration, done: impl Fn() -> bool) -> bool {
    let until = Instant::now() + limit;
    while Instant::now() < until {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    done()
}

fn shell(script: &str) -> Vec<std::ffi::OsString> {
    ["sh", "-c", script].map(Into::into).to_vec()
}

fn alive(pid: &str) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| !stat.contains(") Z "))
}

#[test]
fn l8_stopping_the_window_ends_a_hung_send_with_its_helper_and_refuses_the_next() {
    let root = crate::g2::device_rail::bfx_net_tests::Root::new();
    let pids = root.0.join("pids");
    let script = format!("sleep 600 & echo $$ $! > '{}'; wait", pids.display());
    let sends = Sends::default();
    let worker = sends.clone();
    let send = std::thread::spawn(move || worker.run(bounded(shell(&script), LONGEST)));
    let read = || std::fs::read_to_string(&pids).unwrap_or_default();
    assert!(within(Duration::from_secs(10), || read().ends_with('\n')));
    let held = read();
    assert!(held.split_whitespace().all(alive), "{held}");
    sends.stop();
    assert!(
        within(Duration::from_secs(10), || !held
            .split_whitespace()
            .any(alive)),
        "a helper outlived its window"
    );
    assert!(!send.join().unwrap(), "a stopped send never reads as sent");
    assert!(!sends.run(bounded(shell("exit 0"), LONGEST)));
}

#[test]
fn l8_a_send_answers_by_its_exit_and_a_peer_gone_silent_is_given_up() {
    let sends = Sends::default();
    assert!(sends.run(bounded(shell("exit 0"), LONGEST)));
    assert!(!sends.run(bounded(shell("exit 3"), LONGEST)));
    let started = Instant::now();
    assert!(!sends.run(bounded(shell("sleep 600"), "0.2s")));
    assert!(started.elapsed() < Duration::from_secs(30));
    assert!(sends.running().jobs.is_empty(), "an ended send is not held");
}
