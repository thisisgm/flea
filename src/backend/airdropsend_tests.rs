use super::*;
use crate::backend::testdir::TestDir;
use std::sync::mpsc;
use std::time::Instant;

#[path = "airdrop_identity_tests.rs"]
mod identity;

fn send(paths: Vec<String>) -> Send {
    Send {
        peer: "86:08:04:8a:2b:f4".into(),
        paths,
        request: 7,
        items: Vec::new(),
    }
}

// A stand-in owly: logs its argv, then plays one script of stderr steps, stdout verdict and exit code.
fn stand_in(root: &TestDir, body: &str) -> String {
    let log = root.join("argv.log");
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n{}\n",
        log.display(),
        body
    );
    root.script("owly", &script).to_string_lossy().into_owned()
}

fn owly(path: String) -> Option<Tool> {
    Some(Tool { stack: Stack::Owly, path })
}

// A stand-in omdrop: logs its argv, then plays one script of stdout and stderr sentences and an exit code.
fn omdrop_stand_in(root: &TestDir, body: &str) -> Option<Tool> {
    let log = root.join("argv.log");
    let script = format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n{body}\n", log.display());
    let path = root.script("omdrop", &script).to_string_lossy().into_owned();
    Some(Tool { stack: Stack::Omdrop, path })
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
fn a_delivered_send_reports_owlys_byte_progress_and_passes_files_after_the_double_dash() {
    let root = TestDir::new("airdrop-delivered");
    let owly_path = stand_in(
        &root,
        r#"printf 'looking for "x" for 30 s...\nsending to "x"\naccepted\n\r100 / 400 bytes\r400 / 400 bytes\n' >&2; echo delivered; exit 0"#,
    );
    let (tx, rx) = mpsc::channel();
    let file = root.file("-photo.png", "x").to_string_lossy().into_owned();
    let verdict = run(
        owly(owly_path),
        3,
        &send(vec![file.clone()]),
        &AtomicBool::new(false),
        &tx,
    );
    assert_eq!(verdict, ("delivered".to_string(), String::new()));
    assert_eq!(bytes(&rx), [(100, 400), (400, 400)]);
    let argv = std::fs::read_to_string(root.join("argv.log")).unwrap();
    assert_eq!(argv, format!("send\n--mac=86:08:04:8a:2b:f4\n--\n{file}\n"));
}

#[test]
fn a_declined_or_failed_send_keeps_the_devices_answer_and_owlys_reason() {
    let root = TestDir::new("airdrop-refused");
    let (tx, _rx) = mpsc::channel();
    let declined = stand_in(&root, "echo declined; exit 1");
    assert_eq!(
        run(
            owly(declined),
            3,
            &send(vec!["/x".into()]),
            &AtomicBool::new(false),
            &tx
        )
        .0,
        "declined"
    );
    let gone = stand_in(&root, "echo 'owly: no such receiver found' >&2; exit 2");
    let verdict = run(
        owly(gone),
        3,
        &send(vec!["/x".into()]),
        &AtomicBool::new(false),
        &tx,
    );
    assert_eq!(
        verdict,
        ("failed".to_string(), "no such receiver found".to_string())
    );
    let radio = stand_in(
        &root,
        "echo 'owly: awdl0: ENODEV: No such device' >&2; exit 2",
    );
    assert_eq!(
        run(
            owly(radio),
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
fn a_missing_owly_says_so_and_a_cancel_stops_a_send_in_flight() {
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
        run(owly(slow), 3, &send(vec!["/x".into()]), &cancel, &tx).0,
        "cancelled"
    );
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the cancel waited for owly"
    );
    stopper.join().unwrap();
}

#[test]
fn an_omdrop_send_goes_to_the_address_and_reads_omdrops_own_sentences() {
    let root = TestDir::new("airdrop-omdrop");
    let (tx, _rx) = mpsc::channel();
    let file = root.file("-photo.png", "x").to_string_lossy().into_owned();
    let sent = omdrop_stand_in(&root, "echo 'Sent -photo.png (1 B)'; exit 0");
    let verdict = run(sent, 3, &send(vec![file.clone()]), &AtomicBool::new(false), &tx);
    assert_eq!(verdict, ("delivered".to_string(), String::new()));
    let argv = std::fs::read_to_string(root.join("argv.log")).unwrap();
    assert_eq!(argv, format!("send\n--to=86:08:04:8a:2b:f4\n--\n{file}\n"));
    let declined = omdrop_stand_in(&root, "echo 'They declined it.' >&2; exit 1");
    let refused = run(declined, 3, &send(vec!["/x".into()]), &AtomicBool::new(false), &tx);
    assert_eq!(refused.0, "declined");
    let silent = omdrop_stand_in(&root, "echo 'They never answered: timed out' >&2; exit 1");
    let failed = run(silent, 3, &send(vec!["/x".into()]), &AtomicBool::new(false), &tx);
    assert_eq!(failed, ("failed".to_string(), "They never answered: timed out".to_string()));
}

#[test]
fn an_omdrop_send_that_floods_stdout_or_leaves_stderr_open_still_ends() {
    let root = TestDir::new("airdrop-omdrop-pipes");
    let (tx, _rx) = mpsc::channel();
    // Far more than any pipe holds, before exiting: a pipe nobody drains would block it forever.
    let flood = omdrop_stand_in(&root, "head -c 4194304 /dev/zero | tr '\\0' x; exit 0");
    let started = Instant::now();
    assert_eq!(run(flood, 3, &send(vec!["/x".into()]), &AtomicBool::new(false), &tx).0, "delivered");
    // A descendant still holding stderr after the send exits must not hold the job.
    let lingering = omdrop_stand_in(&root, "sleep 30 & exit 0");
    assert_eq!(run(lingering, 3, &send(vec!["/x".into()]), &AtomicBool::new(false), &tx).0, "delivered");
    // What it said before then still decides the verdict.
    let refused = omdrop_stand_in(&root, "echo 'They declined it.' >&2; sleep 30 & exit 1");
    assert_eq!(run(refused, 3, &send(vec!["/x".into()]), &AtomicBool::new(false), &tx).0, "declined");
    assert!(started.elapsed() < Duration::from_secs(15), "{:?}", started.elapsed());
}

#[test]
fn a_cancelled_omdrop_send_hears_sigterm_so_it_can_stop_its_sender() {
    let root = TestDir::new("airdrop-omdrop-cancel");
    let (mark, ready) = (root.join("terminated"), root.join("trapped"));
    let body = format!(
        "trap 'kill $!; touch \"{}\"; echo Cancelled. >&2; exit 130' TERM\nsleep 30 &\ntouch \"{}\"\nwait",
        mark.display(),
        ready.display()
    );
    let slow = omdrop_stand_in(&root, &body);
    let (tx, _rx) = mpsc::channel();
    let cancel = std::sync::Arc::new(AtomicBool::new(false));
    let flag = std::sync::Arc::clone(&cancel);
    // The cancel waits for the stand-in to have set its trap and started its sender, at most 10 s.
    let stopper = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !ready.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        flag.store(true, Ordering::Relaxed);
        ready.exists()
    });
    assert_eq!(run(slow, 3, &send(vec!["/x".into()]), &cancel, &tx).0, "cancelled");
    assert!(stopper.join().unwrap(), "the stand-in never set its trap and started its sender");
    assert!(mark.exists(), "omdrop was killed before its TERM trap could stop the sender");
}

#[test]
fn a_send_whose_descendant_never_stops_writing_stderr_still_cancels_and_ends() {
    let root = TestDir::new("airdrop-omdrop-chatter");
    // `yes` outlives the script and writes stderr until the job closes its end of the pipe.
    let chatty = omdrop_stand_in(&root, "yes 'Still sending.' >&2 & wait");
    let (tx, _rx) = mpsc::channel();
    let cancel = std::sync::Arc::new(AtomicBool::new(false));
    let flag = std::sync::Arc::clone(&cancel);
    let stopper = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        flag.store(true, Ordering::Relaxed);
    });
    let started = Instant::now();
    assert_eq!(run(chatty, 3, &send(vec!["/x".into()]), &cancel, &tx).0, "cancelled");
    stopper.join().unwrap();
    assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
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
fn omdrop_under_a_path_directory_that_is_not_utf8_is_found_and_runs_by_its_exact_name() {
    use std::os::unix::ffi::OsStrExt;
    let root = TestDir::new("airdrop-find-bytes");
    let dir = root.path().join(std::ffi::OsStr::from_bytes(b"bin-\xff"));
    std::fs::create_dir_all(&dir).unwrap();
    let program = dir.join("omdrop");
    std::fs::write(&program, "#!/bin/sh\necho ran\n").unwrap();
    std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let found = airdrop::find(dir.as_os_str(), omdrop::PROGRAM).expect("found");
    assert_eq!(flea::bytename::text_path(&found).into_owned(), program, "the exact bytes survive");
    let out = std::process::Command::new(flea::bytename::text_name(&found)).output().unwrap();
    assert_eq!(out.stdout, b"ran\n");
}

#[test]
fn owly_is_found_on_path_as_a_shell_finds_it_and_a_folder_named_owly_is_not() {
    let root = TestDir::new("airdrop-find");
    let found = stand_in(&root, "exit 0");
    let missing = root.join("none");
    let plain = TestDir::new("airdrop-find-plain");
    plain.file("owly", "not a program");
    let path = std::env::join_paths([
        missing.clone(),
        plain.path().to_path_buf(),
        root.path().to_path_buf(),
    ])
    .unwrap();
    assert_eq!(
        airdrop::find(&path, airdrop::PROGRAM),
        Some(found),
        "a non-executable owly is skipped"
    );
    std::fs::create_dir_all(missing.join("owly")).unwrap();
    let only_folder = std::env::join_paths([missing]).unwrap();
    assert_eq!(airdrop::find(&only_folder, airdrop::PROGRAM), None);
}

#[test]
fn the_windows_send_line_parses_as_an_airdrop_request_and_the_facts_carry_owly() {
    let line = airdrop::send_line(
        3,
        "86:08:04:8a:2b:f4",
        "Jane's \"iPhone\"",
        &["/a/b c.png".to_string()],
    );
    match crate::backend::proto::parse_request(&line) {
        crate::backend::proto::Request::AirDrop {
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
    assert!(facts.contains(r#""owly":{"installed":"#), "{facts}");
    assert!(facts.contains(r#""omdrop":{"installed":"#), "{facts}");
    let path = std::env::var_os("PATH").unwrap_or_default();
    assert_eq!(parsed.owly_command.is_empty(), airdrop::find(&path, "owly").is_none());
    assert_eq!(parsed.omdrop_command.is_empty(), airdrop::find(&path, "omdrop").is_none());
}

#[test]
fn a_failed_job_says_a_sentence_and_owlys_reason_wins() {
    assert_eq!(job_reason("declined", ""), "The device declined the files.");
    assert_eq!(job_reason("cancelled", ""), "Send cancelled.");
    assert_eq!(job_reason("missing", ""), "AirDrop needs the owly or Omdrop package.");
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
            airdrop: true,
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

#[test]
fn a_send_that_never_stops_writing_stderr_keeps_only_a_bounded_tail() {
    let (tx, _rx) = mpsc::channel();
    let mut said = Said::new(None, 0, 1, String::new(), tx);
    for n in 0..20_000 {
        said.feed(format!("line {n} of noise from the sender\n").as_bytes());
    }
    said.feed("They declined it.\n".as_bytes());
    said.feed(&vec![b'x'; 1 << 20]);
    assert!(said.step.len() <= LINE_MAX, "an unended line grew to {}", said.step.len());
    let kept = said.finish(Duration::ZERO);
    assert!(kept.len() <= KEPT_MAX + LINE_MAX, "kept {} bytes", kept.len());
    assert!(kept.contains("They declined it.\n"), "the last sentence is kept");
    assert!(!kept.contains("line 0 "), "the oldest lines are dropped");
    assert!(kept.starts_with("line "), "only whole lines are dropped");
}
