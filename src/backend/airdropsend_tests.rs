use super::*;
use crate::backend::testdir::TestDir;
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[path = "airdrop_identity_tests.rs"]
mod identity;

fn send(paths: Vec<String>) -> Send {
    Send {
        peer: "86:08:04:8a:2b:f4".into(),
        paths,
        request: 7,
        items: None,
    }
}

// A stand-in cli: logs its argv, then plays one script of stderr steps, stdout verdict and exit code.
fn stand_in(root: &TestDir, body: &str) -> String {
    let log = root.join("argv.log");
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n{}\n",
        log.display(),
        body
    );
    root.script("flea-airdrop", &script)
        .to_string_lossy()
        .into_owned()
}

fn bytes(rx: &mpsc::Receiver<OpMsg>) -> Vec<(u64, u64)> {
    rx.try_iter()
        .filter_map(|m| match m {
            OpMsg::JobEntries {
                id: 3,
                bytes,
                total_bytes,
                ..
            } => Some((bytes, total_bytes)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_delivered_send_reports_cli_byte_progress_and_passes_files_after_the_double_dash() {
    let root = TestDir::new("airdrop-delivered");
    let cli = stand_in(
        &root,
        r#"printf '%s\n' '{"event":"progress","bytes":100,"total_bytes":400}' '{"event":"progress","bytes":400,"total_bytes":400}' '{"event":"sent"}'"#,
    );
    let (tx, rx) = mpsc::channel();
    let file = root.file("-photo.png", "x").to_string_lossy().into_owned();
    let verdict = run(
        Some(cli),
        3,
        &send(vec![file.clone()]),
        &AtomicBool::new(false),
        &tx,
    );
    assert_eq!(verdict, ("delivered".to_string(), String::new()));
    assert_eq!(bytes(&rx), [(100, 400), (400, 400)]);
    let argv = std::fs::read_to_string(root.join("argv.log")).unwrap();
    assert_eq!(
        argv,
        format!("send\n--json\n--to\n86:08:04:8a:2b:f4\n--\n{file}\n")
    );
}

// A client holding a menu from before the MAC binding sends a service ID; cli is never run with it.
#[test]
fn a_peer_that_is_not_a_mac_is_stale_and_runs_nothing() {
    let root = TestDir::new("airdrop-service-id");
    let cli = stand_in(&root, "echo delivered; exit 0");
    let (tx, _rx) = mpsc::channel();
    for peer in [
        "3a9f0c2be41d",
        "Jane's iPhone",
        "",
        "--to=86:08:04:8a:2b:f4",
    ] {
        let mut selected = send(vec![root.file("a.png", "x").to_string_lossy().into_owned()]);
        selected.peer = peer.into();
        assert_eq!(
            run(
                Some(cli.clone()),
                3,
                &selected,
                &AtomicBool::new(false),
                &tx
            ),
            ("stale".into(), String::new()),
            "{peer}"
        );
    }
    assert!(!root.join("argv.log").exists(), "cli never ran");
}

#[test]
fn a_declined_or_failed_send_keeps_the_devices_answer_and_cli_reason() {
    let root = TestDir::new("airdrop-refused");
    let (tx, _rx) = mpsc::channel();
    let declined = stand_in(
        &root,
        r#"echo '{"event":"failed","code":"declined"}'; exit 1"#,
    );
    assert_eq!(
        run(
            Some(declined),
            3,
            &send(vec!["/x".into()]),
            &AtomicBool::new(false),
            &tx
        )
        .0,
        "declined"
    );
    let gone = stand_in(
        &root,
        r#"echo '{"event":"failed","code":"no_peer","reason":"no such receiver found"}'; exit 1"#,
    );
    let verdict = run(
        Some(gone),
        3,
        &send(vec!["/x".into()]),
        &AtomicBool::new(false),
        &tx,
    );
    assert_eq!(
        verdict,
        ("no_peer".to_string(), "no such receiver found".to_string())
    );
    let radio = stand_in(
        &root,
        "echo 'flea-airdrop: awdl0: ENODEV: No such device' >&2; exit 2",
    );
    assert_eq!(
        run(
            Some(radio),
            3,
            &send(vec!["/x".into()]),
            &AtomicBool::new(false),
            &tx
        )
        .1,
        "awdl0: ENODEV: No such device"
    );
}

#[test]
fn a_missing_cli_says_so_and_a_cancel_stops_a_send_in_flight() {
    let (tx, _rx) = mpsc::channel();
    assert_eq!(
        run(
            None,
            3,
            &send(vec!["/x".into()]),
            &AtomicBool::new(false),
            &tx
        )
        .0,
        "missing"
    );
    let root = TestDir::new("airdrop-cancel");
    let slow = stand_in(&root, "exec sleep 30");
    let cancel = std::sync::Arc::new(AtomicBool::new(false));
    let flag = std::sync::Arc::clone(&cancel);
    let stopper = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        flag.store(true, Ordering::Relaxed);
    });
    let started = Instant::now();
    assert_eq!(
        run(Some(slow), 3, &send(vec!["/x".into()]), &cancel, &tx).0,
        "cancelled"
    );
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the cancel waited for cli"
    );
    stopper.join().unwrap();
}

#[test]
fn cancelling_during_teardown_keeps_the_confirmed_delivery_in_the_reply_and_job() {
    use crate::backend::{jobevents, jobs::State, jobwork, opsdispatch::Ops};

    let root = TestDir::new("airdrop-late-cancel");
    let marker = root.join("sent");
    let cli = stand_in(
        &root,
        &format!(
            r#"trap 'exit 0' TERM
echo '{{"event":"sent"}}'
touch '{}'
for i in 1 2 3 4 5; do sleep 1; done
exit 1"#,
            marker.display()
        ),
    );
    let (tx, _rx) = mpsc::channel();
    let mut ops = Ops::new(tx.clone());
    let mut out = Vec::new();
    let transfer = send(vec![root.join("stale").to_string_lossy().into_owned()]);
    ops.jobs.submit(
        &mut out,
        3,
        jobwork::Spec {
            kind: "send",
            label: "Sending",
            target: None,
        },
        jobwork::Work::Send {
            peer: transfer.peer.clone(),
            name: "Phone".into(),
            paths: transfer.paths.clone(),
            request: transfer.request,
            selection: Some(Vec::new()),
            transport: jobwork::SendTransport::AirDrop,
        },
        &ops.detached,
        &tx,
    );
    let cancel = ops.jobs.rows[0].cancel.clone();
    let flag = cancel.clone();
    let stopper = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(3);
        while !marker.exists() {
            assert!(Instant::now() < deadline, "the stand-in never sent");
            std::thread::sleep(Duration::from_millis(10));
        }
        flag.store(true, Ordering::Relaxed);
    });
    let (code, reason) = run(Some(cli), 3, &transfer, &cancel, &tx);
    stopper.join().unwrap();
    let line = sent_line(transfer.request, &code, &reason);
    assert_eq!(airdrop::sent(&line).unwrap().1, "delivered");
    jobevents::observe(
        &mut out,
        &mut ops,
        &OpMsg::JobDone {
            id: 3,
            failed: Vec::new(),
            error: String::new(),
            line,
        },
    );
    let job = &ops.jobs.rows[0];
    assert!(job.state == State::Done && !job.cancelled);
    assert_eq!(job.done, 1);
}

#[test]
fn the_reply_line_names_its_request_and_only_delivered_is_ok() {
    assert_eq!(
        sent_line(4, "delivered", ""),
        r#"{"t":"airdropsent","id":4,"ok":true,"code":"delivered","reason":""}"#
    );
    assert_eq!(
        sent_line(4, "failed", "a \"b\""),
        r#"{"t":"airdropsent","id":4,"ok":false,"code":"failed","reason":"a \"b\""}"#
    );
}

#[test]
fn sibling_binary_wins_then_lookup_falls_back_to_an_executable_on_path() {
    let root = TestDir::new("airdrop-find");
    let sibling = stand_in(&root, "exit 0");
    let other = TestDir::new("airdrop-path");
    let found = stand_in(&other, "exit 0");
    let plain = TestDir::new("airdrop-find-plain");
    plain.file("flea-airdrop", "not executable");
    let directory = TestDir::new("airdrop-find-directory");
    std::fs::create_dir(directory.join("flea-airdrop")).unwrap();
    let path = std::env::join_paths([plain.path(), directory.path(), other.path()]).unwrap();
    assert_eq!(
        airdrop::resolve(Some(&root.join("flea")), Some(&path)),
        Some(sibling.into())
    );
    assert_eq!(
        airdrop::resolve(Some(&plain.join("flea")), Some(&path)),
        Some(found.into())
    );
    assert_eq!(
        airdrop::resolve(None, Some(directory.path().as_os_str())),
        None
    );
}

#[test]
fn the_windows_send_line_parses_as_an_airdrop_request_and_the_facts_carry_cli() {
    let line = airdrop::send_line(
        3,
        "86:08:04:8a:2b:f4",
        "Jane's \"iPhone\"",
        &["/a/b c.png".to_string()],
        0,
    );
    match crate::backend::proto::parse_request(&line) {
        crate::backend::proto::Request::PeerSend {
            transport: crate::backend::jobwork::SendTransport::AirDrop,
            menu_id: 0,
            peer,
            name,
            paths,
            id,
        } => {
            assert_eq!(
                (peer.as_str(), name.as_str(), paths, id),
                (
                    "86:08:04:8a:2b:f4",
                    "Jane's \"iPhone\"",
                    vec!["/a/b c.png".to_string()],
                    3
                )
            );
        }
        _ => panic!("{line} did not parse as an AirDrop send"),
    }
    let facts = crate::backend::providers::facts();
    let parsed = flea::ui_logic_send_share::providers::parse_facts(&facts).expect("facts parse");
    assert!(facts.contains(r#""airdrop":{"installed":"#), "{facts}");
    assert_eq!(
        parsed.airdrop_command.is_empty(),
        airdrop::discover().is_none()
    );
}

#[test]
fn a_failed_job_says_a_sentence_and_cli_reason_wins() {
    assert_eq!(job_reason("declined", ""), "The device declined the files.");
    assert_eq!(job_reason("cancelled", ""), "Send cancelled.");
    assert_eq!(
        job_reason("missing", ""),
        "The bundled flea-airdrop executable is missing."
    );
    assert_eq!(
        job_reason("failed", ""),
        "AirDrop could not finish the transfer."
    );
    assert_eq!(job_reason("failed", "timed out"), "timed out");
}

#[test]
fn the_job_card_uses_the_device_name_when_available() {
    let mut jobs = crate::backend::jobs::Jobs::default();
    let (tx, _rx) = mpsc::channel();
    let mut out = Vec::new();
    for (job, name) in [(1, "Jane's iPhone"), (2, "")] {
        let work = crate::backend::jobwork::Work::Send {
            peer: "86:08:04:8a:2b:f4".into(),
            name: name.into(),
            paths: vec!["/nonexistent/flea-airdrop-head/a.png".into()],
            request: job,
            selection: Some(Vec::new()),
            transport: crate::backend::jobwork::SendTransport::AirDrop,
        };
        let spec = crate::backend::jobwork::Spec {
            kind: "send",
            label: "Sending",
            target: None,
        };
        jobs.submit(
            &mut out,
            job,
            spec,
            work,
            &crate::backend::opscancel::DetachedJobs::new(),
            &tx,
        );
    }
    let targets: Vec<&str> = jobs.rows.iter().map(|job| job.target.as_str()).collect();
    assert_eq!(
        targets,
        ["Jane's iPhone", "86:08:04:8a:2b:f4"],
        "an older window's send without a name keeps the ID"
    );
}
