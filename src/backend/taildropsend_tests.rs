use super::*;
use crate::backend::jobevents;
use crate::backend::jobwork::{SendTransport, Spec, Work};
use crate::backend::opsdispatch::Ops;
use crate::backend::proto::{parse_request, Request};
use crate::backend::testdir::TestDir;
use std::process::Command;
use std::sync::mpsc::channel;

fn shell_command(script: &str) -> Command {
    let mut cmd = Command::new("sh");
    cmd.arg("-c").arg(script);
    cmd
}

#[test]
fn taildrop_request_parses_and_emits_roots_and_provider() {
    let line = r#"{"c":"taildrop","op":"send","id":11,"peer":"nas.tail.ts.net","name":"NAS","paths":["/tmp/a.txt","/tmp/b.txt"]}"#;
    let Request::PeerSend { transport: SendTransport::Taildrop, peer, name, paths, id, menu_id: 0 } = parse_request(line) else {
        panic!("expected a Taildrop peer send");
    };
    assert_eq!(peer, "nas.tail.ts.net");
    assert_eq!(name, "NAS");
    assert_eq!(paths, vec!["/tmp/a.txt", "/tmp/b.txt"]);
    assert_eq!(id, 11);

    let (tx, _rx) = channel();
    let mut ops = Ops::new(tx);
    let mut out = Vec::new();
    let work = Work::Send {
        peer,
        name,
        paths: paths.clone(),
        request: id,
        selection: Some(Vec::new()),
        transport: SendTransport::Taildrop,
    };
    ops.jobs.submit(
        &mut out,
        5,
        Spec { kind: "send", label: "Sending", target: None },
        work,
        &ops.detached,
        &ops.tx,
    );
    let text = String::from_utf8_lossy(&out);
    let roots = text.lines().find(|l| l.starts_with(r#"{"t":"roots""#)).expect("roots line");
    assert_eq!(
        roots,
        r#"{"t":"roots","id":5,"job":true,"kind":"send","requestId":11,"paths":["/tmp/a.txt","/tmp/b.txt"]}"#
    );
    let job_line = text.lines().find(|l| l.starts_with(r#"{"t":"job""#)).expect("job line");
    assert!(job_line.contains(r#""provider":"taildrop""#), "{job_line}");
    assert!(job_line.contains(r#""target":"NAS""#), "{job_line}");
    assert!(job_line.contains(r#""total":2"#), "{job_line}");
}

#[test]
fn multi_file_taildrop_batches_into_one_cli_invocation() {
    let dir = TestDir::new("taildrop-batch");
    let f1 = dir.file("one.txt", "hello");
    let f2 = dir.file("two.txt", "world!");
    let log = dir.path().join("invocations.log");
    let paths = vec![
        f1.to_string_lossy().into_owned(),
        f2.to_string_lossy().into_owned(),
    ];
    let log_str = log.to_string_lossy().into_owned();
    let cancel = AtomicBool::new(false);
    let outcome = drive(
        |peer, files| {
            let mut cmd = shell_command("printf '%s\\n' \"$@\" >> \"$TAILDROP_LOG\"");
            cmd.env("TAILDROP_LOG", &log_str)
                .arg("sh")
                .arg(peer)
                .args(files);
            Ok(cmd)
        },
        "nas.tail.ts.net",
        &paths,
        Duration::from_secs(5),
        &cancel,
    );
    assert_eq!(outcome, Outcome::Ok);
    let lines: Vec<String> = std::fs::read_to_string(&log)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(lines, vec!["nas.tail.ts.net", &paths[0], &paths[1]]);
}

fn alive(pid: &str) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| !stat.contains(") Z "))
}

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

#[test]
fn a_jobs_cancel_kills_the_taildrop_child_with_its_helper_and_clears_the_job() {
    let dir = TestDir::new("taildrop-cancel");
    let paths = vec![dir.file("big.bin", "payload").to_string_lossy().into_owned()];
    let pids = dir.path().join("pids");
    let (tx, _rx) = channel();
    let mut ops = Ops::new(tx);
    let mut out = Vec::new();
    let cancel = Arc::new(AtomicBool::new(false));
    ops.jobs.adopt(&mut out, 7, "send", "Sending", 1, Arc::clone(&cancel));
    ops.detached.insert(7, &cancel);

    let script = format!("sleep 600 & echo $$ $! > '{}'; wait", pids.display());
    let sender = std::thread::spawn(move || {
        drive(|_, _| Ok(shell_command(&script)), "nas", &paths, Duration::from_secs(20), &cancel)
    });
    let read = || std::fs::read_to_string(&pids).unwrap_or_default();
    assert!(within(Duration::from_secs(10), || read().ends_with('\n')), "the stand-in never started");
    let held = read();
    assert!(held.split_whitespace().all(alive), "{held}");

    jobevents::request(&mut out, &mut ops, r#"{"c":"jobs","op":"cancel","id":7}"#);
    assert_eq!(sender.join().unwrap(), Outcome::Cancelled);
    assert!(
        within(Duration::from_secs(5), || !held.split_whitespace().any(alive)),
        "a cancelled send left a process behind: {held}"
    );

    out.clear();
    let done = OpMsg::JobDone {
        id: 7,
        failed: Vec::new(),
        error: CANCELLED.into(),
        line: sent_line(9, false, true, CANCELLED),
    };
    jobevents::observe(&mut out, &mut ops, &done);
    let text = String::from_utf8_lossy(&out);
    assert!(text.contains(r#""state":"done""#), "{text}");
    assert!(text.contains(r#""cancelled":true"#), "{text}");
    assert!(text.contains(r#""reason":"""#), "{text}");
}

// The cancel lands after the worker queued its verdict and before the loop reads it.
fn cancel_then_observe(line: &str, error: &str) -> String {
    let (tx, _rx) = channel();
    let mut ops = Ops::new(tx);
    let mut out = Vec::new();
    let cancel = Arc::new(AtomicBool::new(false));
    ops.jobs.adopt(&mut out, 7, "send", "Sending", 2, Arc::clone(&cancel));
    ops.detached.insert(7, &cancel);
    jobevents::request(&mut out, &mut ops, r#"{"c":"jobs","op":"cancel","id":7}"#);
    assert!(cancel.load(Ordering::Relaxed), "the cancel never reached the job");
    out.clear();
    let done = OpMsg::JobDone { id: 7, failed: Vec::new(), error: error.into(), line: line.into() };
    jobevents::observe(&mut out, &mut ops, &done);
    let text = String::from_utf8(out).unwrap();
    text.lines().find(|l| l.starts_with(r#"{"t":"job""#)).expect("job line").to_owned()
}

fn localsend_line(ok: bool, reason: &str) -> String {
    format!(r#"{{"t":"localsendsent","id":9,"ok":{ok},"reason":"{reason}"}}"#)
}

fn assert_has(job: &str, fields: &[&str]) {
    for field in fields {
        assert!(job.contains(field), "{field} missing: {job}");
    }
}

#[test]
fn a_cancel_that_races_a_finished_send_keeps_it_sent() {
    for line in [sent_line(9, true, false, ""), localsend_line(true, "")] {
        let job = cancel_then_observe(&line, "");
        assert_has(&job, &[r#""state":"done""#, r#""cancelled":false"#, r#""done":2"#]);
    }
}

#[test]
fn a_cancel_that_races_a_failed_send_keeps_its_failure_and_reason() {
    let offline = "peer offline";
    for line in [sent_line(9, false, false, offline), localsend_line(false, offline)] {
        let job = cancel_then_observe(&line, offline);
        assert_has(&job, &[r#""state":"failed""#, r#""cancelled":false"#, r#""reason":"peer offline""#]);
    }
}

#[test]
fn a_send_that_says_it_was_cancelled_ends_cancelled() {
    for line in [sent_line(9, false, true, CANCELLED), localsend_line(false, CANCELLED)] {
        let job = cancel_then_observe(&line, CANCELLED);
        assert_has(&job, &[r#""state":"done""#, r#""cancelled":true"#, r#""done":0"#, r#""reason":"""#]);
    }
}

#[test]
fn taildrop_reports_stderr_reason_refuses_folders_and_bounds_timeout() {
    let dir = TestDir::new("taildrop-errors");
    let f1 = dir.file("a.txt", "abc");
    let sub = dir.dir("folder");
    let cancel = AtomicBool::new(false);

    let folder_err = drive(
        |_, _| Ok(shell_command("exit 0")),
        "nas",
        &[sub.to_string_lossy().into_owned()],
        Duration::from_secs(5),
        &cancel,
    );
    assert_eq!(
        folder_err,
        Outcome::Failed("folder is a folder, and Taildrop sends only files.".into())
    );

    let stderr_err = drive(
        |_, _| Ok(shell_command("printf 'first line\npeer refused transfer\x07\n' >&2; exit 1")),
        "nas",
        &[f1.to_string_lossy().into_owned()],
        Duration::from_secs(5),
        &cancel,
    );
    assert_eq!(stderr_err, Outcome::Failed("peer refused transfer".into()));

    let timed_out = drive(
        |_, _| Ok(shell_command("exec sleep 60")),
        "nas",
        &[f1.to_string_lossy().into_owned()],
        Duration::from_millis(80),
        &cancel,
    );
    assert_eq!(timed_out, Outcome::Failed("Taildrop transfer timed out.".into()));
}

// An empty selection fails validation after the sizes are read, so neither job starts its sender.
#[test]
fn both_send_jobs_report_their_total_size_from_the_worker() {
    let dir = TestDir::new("send-total-bytes");
    let paths = vec![
        dir.file("a.bin", &"x".repeat(4096)).to_string_lossy().into_owned(),
        dir.file("b.bin", &"y".repeat(8192)).to_string_lossy().into_owned(),
    ];
    for (id, transport, provider) in [
        (21, SendTransport::LocalSend, "localsend"),
        (22, SendTransport::Taildrop, "taildrop"),
    ] {
        let (tx, rx) = channel();
        let mut ops = Ops::new(tx);
        let mut out = Vec::new();
        let work = Work::Send {
            peer: "nas".into(),
            name: "NAS".into(),
            paths: paths.clone(),
            request: 3,
            selection: Some(Vec::new()),
            transport,
        };
        let spec = Spec { kind: "send", label: "Sending", target: None };
        ops.jobs.submit(&mut out, id, spec, work, &ops.detached, &ops.tx);
        assert!(!String::from_utf8_lossy(&out).contains(r#""totalBytes":12288"#), "{provider}");
        out.clear();
        let sizes = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        jobevents::observe(&mut out, &mut ops, &sizes);
        let text = String::from_utf8_lossy(&out);
        assert!(text.contains(r#""totalBytes":12288"#), "{provider} held its size back: {text}");
        assert!(text.contains(&format!(r#""provider":"{provider}""#)), "{text}");
        let ended = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(matches!(ended, OpMsg::JobDone { id: ended, .. } if ended == id), "{provider}");
    }
}
