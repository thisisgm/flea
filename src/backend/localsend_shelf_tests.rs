use super::*;
use crate::backend::testdir::TestDir;
use crate::shelfops::Cancellable;
use flea::ui_logic_send_share::localsend::APP_OPEN;
use std::time::Instant;

fn scan(devices: &[(&str, &str)], code: &'static str, reason: &str) -> discovery::Peers {
    let devices = devices.iter().map(|(ip, name)| (ip.parse().unwrap(), name.to_string())).collect();
    discovery::Peers { devices, code, reason: reason.to_string() }
}

#[test]
fn two_devices_with_one_name_stay_two_devices() {
    let found = listed(scan(&[("192.0.2.7", "Twin"), ("192.0.2.8", "Twin")], "", "")).unwrap();
    assert_eq!(
        found,
        [("192.0.2.7".to_string(), "Twin".to_string()), ("192.0.2.8".to_string(), "Twin".to_string())]
    );
}

#[test]
fn a_quiet_network_is_an_empty_list_and_a_scan_that_could_not_run_says_why() {
    assert_eq!(listed(scan(&[], NO_PEERS, "nobody")), Ok(Vec::new()));
    assert_eq!(listed(scan(&[], APP_OPEN, "Close it")), Err("Close it".to_string()));
}

// The marker is what `flea shelf cancel` writes, and the send is the one the shelf's verb runs.
#[test]
fn the_shelf_cancel_marker_stops_a_send_that_is_still_running() {
    let dir = TestDir::new("shelf-localsend-cancel");
    let cli = dir.script("localsend-cli", "#!/bin/sh\nexec sleep 20\n");
    let marker = dir.path().join("cancel");
    std::fs::write(&marker, "left by an earlier run").unwrap();
    let started = Instant::now();
    let run = Cancellable::at(marker.clone());
    let writer = {
        let marker = marker.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            std::fs::write(marker, "cancel\n").unwrap();
        })
    };
    let port = super::super::ephemeral(DEFAULT_PORT).unwrap();
    let paths = ["/d/one.txt".to_string()];
    let sent = super::super::drive(
        cli.to_str().unwrap(), port, "Twin", "192.0.2.7", &paths, Duration::from_secs(15), &run.flag,
    );
    let took = started.elapsed();
    writer.join().unwrap();
    assert_eq!(sent, Err(super::super::CANCELLED.to_string()));
    assert!(took >= Duration::from_millis(250), "the old marker cancelled this run");
    assert!(took < Duration::from_secs(5));
    drop(run);
    assert!(!marker.exists(), "the run takes its marker away");
}
