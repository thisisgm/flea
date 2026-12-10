use super::*;

pub(super) const POLL_TIMEOUT: Duration = Duration::from_secs(5);
const POLL_INTERVAL: Duration = Duration::from_millis(10);

pub(super) fn wait_until(start_delay: Duration, ready: impl Fn() -> bool) -> bool {
    let deadline = std::time::Instant::now() + start_delay + POLL_TIMEOUT;
    while !ready() {
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(POLL_INTERVAL);
    }
    true
}

pub(super) fn watch_cut(root: &Path) {
    let observed = root.join("cut-observed");
    // Observe the real handler outside signal context. Dispatch exits the subprocess.
    std::thread::spawn(move || {
        while !CUT.load(Ordering::SeqCst) {
            std::thread::sleep(POLL_INTERVAL);
        }
        fs::write(observed, "").unwrap();
    });
}

fn shell_poll(check: &str) -> String {
    let polls = POLL_TIMEOUT.as_millis() / POLL_INTERVAL.as_millis();
    let seconds = POLL_INTERVAL.as_secs_f64();
    format!("for _ in $(seq {polls}); do\n    {check}\n    sleep {seconds}\ndone")
}

pub(super) fn install_nmcli(fixture: &Fixture) {
    let held = shell_poll(&format!(
        r#"[ -e "$root/{WANT_FILE}" ] && flock -xn -E 4 "$root/{WANT_FILE}" true
    [ "$?" -eq 4 ] && exit 4"#
    ));
    let giving_back = shell_poll(r#"[ -e "$root/continue-give-back" ] && break"#);
    fixture.executable(
        "nmcli",
        &format!(
            r#"#!/bin/sh
root=$FLEA_TEST_HANDBACK_ROOT
case "$*" in
*"connection show --active")
    if [ "$FLEA_TEST_HANDBACK_MODE" = original ] && [ -e "$root/radio-started" ]; then
        : > "$root/give-back-started"
        {giving_back}
    fi
    cat "$root/active" ;;
*"connection up uuid "*)
    printf '%s\n' "$FLEA_TEST_HANDBACK_MODE" >> "$root/up-modes"
    if [ "$FLEA_TEST_HANDBACK_MODE" = recover ] && [ -e "$root/cut-in-recovery" ]; then
        : > "$root/recovery-up-started"
        {held}
    fi
    [ -e "$root/refuse" ] && exit 4
    cp "$root/up" "$root/active" ;;
*) exit 2 ;;
esac
"#
        ),
    );
}

#[test]
fn a_cut_carries_owed_wifi_into_the_next_lease() {
    let fixture = Fixture::new();
    fixture.recovery_script(&shell_poll(
        r#"[ -e "$FLEA_TEST_HANDBACK_ROOT/check-carry" ] && break"#,
    ));
    let mut cut = fixture
        .command("cut", Some(&fixture.0))
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let status = cut.wait();
    let carry = fs::read_to_string(fixture.path(CARRY_FILE));
    let before = fs::read_to_string(fixture.path("active"));
    let next = fixture.command("next", Some(&fixture.0)).output();
    let release = fs::write(fixture.path("check-carry"), "");
    drain_recovery(&mut cut);
    assert!(status.unwrap().success());
    assert_eq!(carry.unwrap(), format!("{HOME} wlp3s0\n"));
    assert_eq!(before.unwrap(), "");
    let next = next.unwrap();
    assert!(next.status.success(), "{next:?}");
    release.unwrap();
    fixture.assert_restored();
    assert_eq!(fixture.up_modes(), "next\n");
    assert!(!fixture.path(CARRY_FILE).exists());
}

#[test]
fn a_waiting_replacement_takes_over_an_in_progress_recovery() {
    let fixture = Fixture::new();
    let ticket = recovery_ticket(&fixture);
    fs::write(fixture.path("cut-in-recovery"), "").unwrap();
    let mut recovering = fixture
        .command("recover", Some(&fixture.0))
        .stdin(ticket)
        .spawn()
        .unwrap();
    let started = fixture.wait_for(
        "recovery-up-started",
        super::super::recovery::RECOVERY_DELAY,
    );
    let next = started.then(|| fixture.command("next", Some(&fixture.0)).output());
    assert!(recovering.wait().unwrap().success());
    let next = next
        .expect("recovery never tried to activate Wi-Fi")
        .unwrap();
    assert!(next.status.success(), "{next:?}");
    fixture.assert_restored();
    assert_eq!(fixture.up_modes(), "recover\nnext\n");
    assert!(!fixture.path(CARRY_FILE).exists());
    let want = File::open(fixture.path(WANT_FILE)).unwrap();
    want.try_lock().unwrap();
}

#[test]
fn an_unheld_replacement_lock_does_not_cut_recovery() {
    let fixture = Fixture::new();
    let ticket = recovery_ticket(&fixture);
    fs::write(fixture.path(WANT_FILE), "").unwrap();
    let output = fixture
        .command("recover", Some(&fixture.0))
        .stdin(ticket)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    fixture.assert_restored();
    assert_eq!(fixture.up_modes(), "recover\n");
    assert!(!fixture.path(CARRY_FILE).exists());
}

#[test]
fn a_recovery_lock_error_is_reported_and_wifi_is_restored() {
    let fixture = Fixture::new();
    let ticket = recovery_ticket(&fixture);
    fs::create_dir(fixture.path(HANDBACK_LOCK)).unwrap();
    let output = fixture
        .command("recover", Some(&fixture.0))
        .stdin(ticket)
        .stdout(Stdio::piped())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let log = String::from_utf8(output.stdout).unwrap();
    assert!(
        log.contains("AirDrop Wi-Fi lock handback for recovery:"),
        "{log}"
    );
    fixture.assert_restored();
    assert_eq!(fixture.up_modes(), "recover\n");
}

fn recovery_ticket(fixture: &Fixture) -> File {
    fs::write(fixture.path("active"), "").unwrap();
    let path = fixture.path(CARRY_FILE);
    fs::write(&path, format!("{HOME} wlp3s0\n")).unwrap();
    File::open(path).unwrap()
}

#[test]
fn a_fresh_carry_is_taken_once_and_a_stale_one_is_dropped() {
    let fixture = Fixture::new();
    let carry = fixture.path(CARRY_FILE);
    let text = format!("{HOME} wlp3s0\n");
    fs::write(&carry, &text).unwrap();
    assert_eq!(take_carry(&carry), airdrop_wifi::carried(&text));
    assert!(!carry.exists());
    assert!(take_carry(&carry).is_empty());

    fs::write(&carry, &text).unwrap();
    let old = std::time::SystemTime::now() - CARRY_FRESH - Duration::from_secs(1);
    File::options()
        .write(true)
        .open(&carry)
        .unwrap()
        .set_modified(old)
        .unwrap();
    fs::write(fixture.path("active"), "").unwrap();
    let output = fixture
        .command("next", Some(&fixture.0))
        .stdout(Stdio::piped())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let log = String::from_utf8(output.stdout).unwrap();
    let prefix = format!(
        "flea: AirDrop Wi-Fi discard stale carry {}: ",
        carry.display()
    );
    let stale = log.lines().find_map(|line| line.strip_prefix(&prefix));
    let age = stale
        .and_then(|line| line.strip_suffix(" seconds old, dropping 1 connection(s)"))
        .and_then(|seconds| seconds.parse::<u64>().ok());
    assert!(
        age.is_some_and(|seconds| seconds >= CARRY_FRESH.as_secs()),
        "{log}"
    );
    assert!(!fixture.path("up-modes").exists());
    assert!(!carry.exists());
}

#[test]
fn an_unreadable_carry_reports_the_read_error() {
    let fixture = Fixture::new();
    let carry = fixture.path(CARRY_FILE);
    fs::write(&carry, [0xff]).unwrap();
    let output = fixture
        .command("next", Some(&fixture.0))
        .stdout(Stdio::piped())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let log = String::from_utf8(output.stdout).unwrap();
    assert!(
        log.contains(&format!(
            "flea: AirDrop Wi-Fi read carry {}: ",
            carry.display()
        )),
        "{log}"
    );
    assert!(!carry.exists());
}
