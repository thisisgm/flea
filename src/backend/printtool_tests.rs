use super::*;
use crate::backend::testdir::TestDir;

#[test]
fn stderr_and_exit_status_survive_a_tool_refusal() {
    let d = TestDir::new("print-tool-refusal");
    let stub = d.script("refuse", "#!/bin/sh\nprintf '%s\\n' 'first line' 'printer is paused' >&2\nexit 1\n");
    let error = run(&[stub.to_string_lossy().into_owned()], &AtomicBool::new(false), QUERY_WAIT).unwrap_err();
    assert_eq!(error.message, "printer is paused");
    assert!(!error.lingering);
}

#[test]
fn print_tool_missing_encoder_diagnostic_is_not_masked_by_fallback() {
    let d = TestDir::new("print-tool-missing-encoder");
    let stub = d.script("refuse", "#!/bin/sh\nprintf '%s\\n' \"magick: no encode delegate for this image format AVIF\" \"magick: WriteBlob Failed avif:/work/output.avif @ error/png.c\" >&2\nexit 1\n");
    let error = run(&[stub.to_string_lossy().into_owned()], &AtomicBool::new(false), QUERY_WAIT).unwrap_err();
    assert_eq!(error.message, "magick: no encode delegate for this image format AVIF");
    assert!(!error.lingering);
}

#[test]
fn a_tool_deadline_kills_the_whole_process_group() {
    let d = TestDir::new("print-tool-timeout");
    let stub = d.script("wait", "#!/bin/sh\nsleep 30 &\nwait\n");
    let start = Instant::now();
    let error = run(&[stub.to_string_lossy().into_owned()], &AtomicBool::new(false), Duration::from_millis(80)).unwrap_err();
    assert!(error.message.contains("took longer"), "{}", error.message);
    assert!(start.elapsed() < Duration::from_secs(4));
    assert!(!error.lingering, "the group's pipe writers exited");
}

#[test]
fn output_is_drained_but_never_kept_without_a_bound() {
    let d = TestDir::new("print-tool-output");
    let stub = d.script("loud", "#!/bin/sh\nhead -c 100000 /dev/zero\n");
    let error = run(&[stub.to_string_lossy().into_owned()], &AtomicBool::new(false), QUERY_WAIT).unwrap_err();
    assert_eq!(error.message, "the tool returned too much output");
}

#[test]
fn a_printer_with_many_options_is_read_up_to_its_own_bound() {
    let d = TestDir::new("print-tool-options");
    let stub = d.script("options", "#!/bin/sh\nhead -c $1 /dev/zero\n");
    let read = |bytes: usize| {
        let argv = [stub.to_string_lossy().into_owned(), bytes.to_string()];
        run_capped(&argv, &|| false, QUERY_WAIT, false, OPTIONS_CAP).map(|out| out.len()).map_err(|e| e.message)
    };
    assert_eq!(read(OPTIONS_CAP), Ok(OPTIONS_CAP));
    assert_eq!(read(OPTIONS_CAP + 1), Err("the tool returned too much output".into()));
}

// A child of the tool holds the pipes open after the tool exits; the wait must be on the pipe, never a sleep.
#[test]
fn a_finished_tool_is_waited_for_on_its_pipes() {
    let d = TestDir::new("print-tool-pipes");
    let gate = d.join("gate");
    crate::backend::fifotest::mkfifo(&gate);
    let mut hold = std::fs::OpenOptions::new().read(true).write(true).open(&gate).unwrap();
    let stub = d.script("holder", "#!/bin/sh\n(read _ < \"$1\") &\nexit 0\n");
    let argv = [stub, gate].map(|p| p.to_string_lossy().into_owned());
    let (tx, rx) = channel();
    let tool = std::thread::spawn(move || {
        tx.send(std::fs::read_link("/proc/thread-self").unwrap()).unwrap();
        run_with(&argv, &|| false, Duration::from_secs(30), false)
    });
    let task = Path::new("/proc").join(rx.recv().unwrap()).join("syscall");
    let blocked = loop {
        let text = std::fs::read_to_string(&task).unwrap();
        match text.split_whitespace().next().and_then(|n| n.parse::<i64>().ok()) {
            Some(n) if n == libc::SYS_futex || n == libc::SYS_clock_nanosleep => break n,
            _ => std::thread::yield_now(),
        }
    };
    std::io::Write::write_all(&mut hold, b"\n").unwrap();
    assert_eq!(tool.join().unwrap().unwrap(), "");
    assert_eq!(blocked, libc::SYS_futex);
}

#[test]
fn publication_never_overwrites_a_source_or_a_new_collision() {
    let d = TestDir::new("print-convert-publish");
    let source = d.file("source.png", "original");
    let output = d.join("staged.png");
    d.assert_contains(&source);
    d.assert_contains(&output);
    stage(&source, &output, &|| false).unwrap();
    assert_eq!(std::fs::read_to_string(&output).unwrap(), "original");
    assert!(publish(&output, &source, &AtomicBool::new(false)).is_err());
    assert_eq!(std::fs::read_to_string(&source).unwrap(), "original");
    let dest = d.join("result.png");
    d.assert_contains(&dest);
    publish(&output, &dest, &AtomicBool::new(false)).unwrap();
    assert!(!output.exists());
    assert_eq!(std::fs::read_to_string(dest).unwrap(), "original");
    assert!(inputs(&[PathBuf::from("relative.png")], &AtomicBool::new(false)).is_err());
    assert!(inputs(&[source.clone(), source], &AtomicBool::new(false)).is_err());
    assert!(inputs(&[d.dir("directory")], &AtomicBool::new(false)).is_err());
}

// A print tool the system lacks says it is not installed; a missing sandbox launcher keeps its own sentence.
#[test]
fn a_missing_print_tool_is_named_as_not_installed() {
    let cancel = AtomicBool::new(false);
    let missing = run(&["/nonexistent/flea-lpstat".into(), "-e".into()], &cancel, Duration::from_secs(1)).unwrap_err();
    assert_eq!(missing.message, "/nonexistent/flea-lpstat is not installed");
    let gone = std::io::Error::from(std::io::ErrorKind::NotFound);
    assert_eq!(spawn_message(&["lpstat".into()], &gone), "lpstat is not installed");
    assert_eq!(spawn_message(&["bwrap".into()], &gone), "bwrap: item not found");
    assert_eq!(spawn_message(&["/usr/bin/prlimit".into()], &gone), "/usr/bin/prlimit: item not found");
}

#[test]
fn cpu_progress_extends_wait_while_silence_still_times_out() {
    let busy = vec![
        "/usr/bin/python3".into(),
        "-c".into(),
        "import time; end=time.monotonic()+0.45; exec('while time.monotonic()<end: pass'); print('done')".into(),
    ];
    let out = run_with(&busy, &|| false, Duration::from_millis(200), true)
        .expect("CPU-active work extends past the silence wait");
    assert_eq!(out.trim(), "done");

    let silent = vec!["/bin/sleep".into(), "5".into()];
    let err = run_with(&silent, &|| false, Duration::from_millis(120), true).unwrap_err();
    assert!(err.message.contains("took longer"), "silent tool must time out: {}", err.message);
}
