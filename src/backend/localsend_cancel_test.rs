fn wait_for_cancel_probe<T>(mut observe: impl FnMut() -> Option<T>) -> Option<T> {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let result = observe();
        if result.is_some() || Instant::now() >= deadline {
            return result;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn cancellation_interrupts_the_cli_and_reaps_it() -> Result<(), String> {
    let dir = TestDir::new("localsend-cancel");
    let fifo = dir.join("localsend-cli.wait");
    crate::backend::fifotest::mkfifo(&fifo);
    let writer = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&fifo)
        .map_err(|error| format!("could not open the fake CLI wait FIFO: {error}"))?;
    let cli = dir.script(
        "localsend-cli",
        r#"#!/usr/bin/env -S --default-signal=INT /bin/sh
# Arm the trap before publishing readiness, then block in a builtin without a child.
trap ': > "$0.interrupted"; exit 130' INT
exec 3< "$0.wait"
printf '%s\n' "$$" > "$0.pid"
read -r unused <&3
"#,
    );
    let cancel = &AtomicBool::new(false);
    std::thread::scope(|scope| {
        let receipt = dir.join("localsend-cli.interrupted");
        let send = scope.spawn(move || {
            process::observe_interrupt(Duration::from_secs(3), move || {
                // EOF wakes the builtin even if SIGINT landed just before it started reading.
                drop(writer);
            });
            drive(
                cli.to_str().unwrap(),
                "Peer",
                "",
                &["file".into()],
                Duration::from_secs(5),
                cancel,
            )
        });
        let marker = dir.join("localsend-cli.pid");
        let pid = wait_for_cancel_probe(|| {
            std::fs::read_to_string(&marker)
                .ok()?
                .strip_suffix('\n')?
                .parse::<u32>()
                .ok()
        });
        cancel.store(true, Ordering::Relaxed);
        assert_eq!(send.join().unwrap().unwrap_err(), CANCELLED);
        let pid = pid.ok_or("the fake CLI did not publish its PID")?;
        assert!(receipt.exists(), "the fake CLI did not finish its SIGINT trap");
        let proc = std::path::PathBuf::from(format!("/proc/{pid}"));
        assert!(
            wait_for_cancel_probe(|| (!proc.exists()).then_some(())).is_some(),
            "the fake CLI was not reaped"
        );
        Ok(())
    })
}
