use super::*;

#[test]
fn a_cut_carries_owed_wifi_into_the_next_lease() {
    let fixture = Fixture::new();
    fixture.recovery_script(
        r#"for _ in $(seq 500); do
    [ -e "$FLEA_TEST_HANDBACK_ROOT/check-carry" ] && break
    sleep 0.01
done"#,
    );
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
    let started = fixture.wait_for("recovery-up-started");
    let next = started.then(|| fixture.command("next", Some(&fixture.0)).output());
    assert!(recovering.wait().unwrap().success());
    let next = next
        .expect("recovery never tried to activate Wi-Fi")
        .unwrap();
    assert!(next.status.success(), "{next:?}");
    fixture.assert_restored();
    assert_eq!(fixture.up_modes(), "recover\nnext\n");
    assert!(!fixture.path(CARRY_FILE).exists());
    assert!(!fixture.path(WANT_FILE).exists());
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
    assert!(take_carry(&carry).is_empty());
    assert!(!carry.exists());
}
