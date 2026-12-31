use super::*;
use crate::backend::testdir::TestDir;

const STOCK: &str = "folio\nomarchy-browser\nomarchy-terminal\nomarchy-agent\nomacalc\nomawrite\ncliamp\nGame Vibes\n";
const FAKE_DOCK: &str = r#"#!/bin/sh
set -eu
root=${0%/*}
verb=$1
shift
case "$verb:$#" in
    pinned:0)
        test ! -e "$root/fail-read" || exit 23
        printf 'read\n' >> "$root/calls"
        /bin/cat "$root/pins"
        ;;
    pinned:*)
        printf 'write\n' >> "$root/calls"
        if test -e "$root/block-restore"; then
            record="$root/state/flea/default-dock.txt"
            /bin/mv "$record" "$record.before-restore"
            /bin/mkdir "$record"
        fi
        test ! -e "$root/fail-write" || exit 24
        test ! -e "$root/ignore-write" || exit 0
        printf '%s\n' "$@" > "$root/pins"
        if test -e "$root/fail-read-after-write"; then
            : > "$root/fail-read"
        fi
        test ! -e "$root/fail-after-write" || exit 25
        ;;
    *) exit 2 ;;
esac
"#;

struct Dock {
    root: TestDir,
    program: PathBuf,
}

impl Dock {
    fn new(pins: &str) -> Self {
        let root = TestDir::new("omarchy-dock");
        root.file("pins", pins);
        root.file("calls", "");
        let program = root.script("omarchy-dock", FAKE_DOCK);
        Self { root, program }
    }

    fn dir(&self) -> PathBuf {
        self.root.join("state/flea")
    }

    fn claim(&self) -> Result<String, String> {
        claim_with(&self.program, || Ok(self.dir()))
    }

    fn release(&self) -> Result<String, String> {
        release_with(&self.program, &self.dir())
    }

    fn record(&self) -> PathBuf {
        self.dir().join(RECORD)
    }

    fn seed_record(&self, text: &str) {
        self.root.dir("state/flea");
        self.root.file("state/flea/default-dock.txt", text);
    }

    fn pins(&self) -> String {
        fs::read_to_string(self.root.join("pins")).unwrap()
    }

    fn calls(&self) -> String {
        fs::read_to_string(self.root.join("calls")).unwrap()
    }
}

#[test]
fn stock_dock_claim_repeat_and_release_keep_order_and_spaces() {
    let dock = Dock::new(STOCK);
    let claimed = STOCK.replacen("folio", FLEA_DOCK_ID, 1);
    assert_eq!(
        dock.claim().unwrap(),
        "dock: com.thisisgm.flea pinned in place of folio"
    );
    assert_eq!(dock.pins(), claimed);
    assert!(dock.calls().ends_with("write\nread\n"));
    let record = dock.record();
    let expected_record = format!("{MARK}\nfolio\n");
    assert_eq!(fs::read_to_string(&record).unwrap(), expected_record);

    let before = fs::metadata(&record).unwrap().modified().unwrap();
    assert_eq!(dock.claim().unwrap(), ALREADY_PINNED);
    assert_eq!(dock.pins(), claimed);
    assert_eq!(fs::read_to_string(&record).unwrap(), expected_record);
    assert_eq!(fs::metadata(&record).unwrap().modified().unwrap(), before);
    assert_eq!(dock.calls().matches("write\n").count(), 1);

    assert_eq!(
        dock.release().unwrap(),
        "dock: restored folio in place of com.thisisgm.flea"
    );
    assert_eq!(dock.pins(), STOCK);
    assert!(!record.exists());
    let calls = dock.calls();
    assert!(calls.ends_with("write\nread\n"));
    assert_eq!(dock.release().unwrap(), NO_RECORD);
    assert_eq!(dock.calls(), calls);
}

#[test]
fn nautilus_desktop_suffix_is_matched_and_recorded_exactly() {
    let pins = "Game Vibes\norg.gnome.Nautilus.desktop\nother.desktop\n";
    let dock = Dock::new(pins);
    dock.claim().unwrap();
    assert_eq!(
        dock.pins(),
        "Game Vibes\ncom.thisisgm.flea\nother.desktop\n"
    );
    assert_eq!(
        fs::read_to_string(dock.record()).unwrap(),
        format!("{MARK}\norg.gnome.Nautilus.desktop\n")
    );
    dock.release().unwrap();
    assert_eq!(dock.pins(), pins);
}

#[test]
fn only_the_first_default_file_manager_is_replaced() {
    let dock = Dock::new("org.gnome.Nautilus\nfolio\nGame Vibes\n");
    dock.claim().unwrap();
    assert_eq!(dock.pins(), "com.thisisgm.flea\nfolio\nGame Vibes\n");
}

#[test]
fn custom_dock_and_existing_flea_pin_are_left_alone() {
    for (pins, status) in [
        ("another-manager\nGame Vibes\n", NO_DEFAULT),
        ("folio\ncom.thisisgm.flea.desktop\n", ALREADY_PINNED),
        ("\n", NO_DEFAULT),
    ] {
        let dock = Dock::new(pins);
        assert_eq!(dock.claim().unwrap(), status);
        assert_eq!(dock.pins(), pins);
        assert_eq!(dock.calls(), "read\n");
        assert!(!dock.dir().exists());
    }
}

#[test]
fn a_missing_helper_is_a_skip_and_undo_can_retry() {
    let dock = Dock::new(STOCK);
    let absent = dock.root.join("missing-omarchy-dock");
    assert_eq!(
        claim_with(&absent, || panic!("no state needed")).unwrap(),
        SKIPPED
    );
    dock.seed_record(&format!("{MARK}\nfolio\n"));
    assert_eq!(release_with(&absent, &dock.dir()).unwrap(), SKIPPED);
    assert!(dock.record().is_file());
    assert_eq!(dock.pins(), STOCK);
}

#[test]
fn undo_after_a_manual_unpin_only_removes_the_record() {
    let dock = Dock::new("Game Vibes\n");
    dock.seed_record(&format!("{MARK}\nfolio\n"));
    assert_eq!(
        dock.release().unwrap(),
        "dock: nothing to undo, com.thisisgm.flea is no longer pinned"
    );
    assert_eq!(dock.pins(), "Game Vibes\n");
    assert_eq!(dock.calls(), "read\n");
    assert!(!dock.record().exists());
}

#[test]
fn undo_keeps_a_manually_restored_pin_in_its_new_slot() {
    let dock = Dock::new("com.thisisgm.flea.desktop\nGame Vibes\nfolio.desktop\n");
    dock.seed_record(&format!("{MARK}\nfolio\n"));
    dock.release().unwrap();
    assert_eq!(dock.pins(), "Game Vibes\nfolio.desktop\n");
    assert!(!dock.record().exists());
}

#[test]
fn undo_replaces_a_lone_flea_pin() {
    let dock = Dock::new("com.thisisgm.flea\n");
    dock.seed_record(&format!("{MARK}\nfolio\n"));
    dock.release().unwrap();
    assert_eq!(dock.pins(), "folio\n");
}

#[test]
fn foreign_or_corrupt_records_are_refused_without_writes() {
    for text in [
        "folio\n".to_string(),
        format!("{MARK} foreign\nfolio\n"),
        format!("{MARK}\n../folio\n"),
        format!("{MARK}\nfolio\0\n"),
        format!("{MARK}\nfolio\r\n"),
        format!("{MARK}\nfolio\nother\n"),
        format!("{MARK}\n\n"),
    ] {
        let dock = Dock::new(STOCK);
        dock.seed_record(&text);
        assert!(dock.release().is_err());
        assert!(dock.calls().is_empty());
        assert!(dock.claim().is_err());
        assert!(!dock.calls().contains("write"));
        assert_eq!(dock.pins(), STOCK);
        assert_eq!(fs::read_to_string(dock.record()).unwrap(), text);
    }
}

#[test]
fn undo_refuses_a_fifo_in_place_of_the_state_directory() {
    use crate::backend::fifotest::{mkfifo, within};

    let dock = Dock::new(STOCK);
    dock.root.dir("state");
    mkfifo(&dock.dir());
    let (program, dir) = (dock.program.clone(), dock.dir());
    let error = within(
        "undo with a FIFO in place of the state directory",
        move || release_with(&program, &dir).unwrap_err(),
    );
    assert!(error.contains("could not be locked"));
    assert!(dock.calls().is_empty());
}

#[test]
fn helper_errors_and_unconfirmed_writes_leave_no_claim_record() {
    for (flag, error) in [
        ("fail-read", "exit status: 23"),
        ("fail-write", "exit status: 24"),
        ("ignore-write", "did not pin com.thisisgm.flea"),
    ] {
        let dock = Dock::new(STOCK);
        dock.root.file(flag, "");
        assert!(dock.claim().unwrap_err().contains(error));
        assert_eq!(dock.pins(), STOCK);
        assert!(!dock.record().exists());
    }
}

#[test]
fn an_unconfirmed_undo_keeps_the_record_for_retry() {
    let dock = Dock::new("com.thisisgm.flea\n");
    let record = format!("{MARK}\nfolio\n");
    dock.seed_record(&record);
    dock.root.file("ignore-write", "");
    assert!(dock
        .release()
        .unwrap_err()
        .contains("did not restore folio"));
    assert_eq!(fs::read_to_string(dock.record()).unwrap(), record);
}

#[test]
fn a_landed_claim_with_failed_readback_can_still_be_undone() {
    let dock = Dock::new(STOCK);
    dock.root.file("fail-read-after-write", "");
    assert!(dock.claim().unwrap_err().contains("exit status: 23"));
    assert_eq!(dock.pins(), STOCK.replacen("folio", FLEA_DOCK_ID, 1));

    fs::remove_file(dock.root.join("fail-read-after-write")).unwrap();
    fs::remove_file(dock.root.join("fail-read")).unwrap();
    assert_eq!(
        dock.release().unwrap(),
        "dock: restored folio in place of com.thisisgm.flea"
    );
    assert_eq!(dock.pins(), STOCK);
    assert!(!dock.record().exists());
}

#[test]
fn a_failed_dock_write_restores_the_previous_record() {
    let dock = Dock::new(STOCK);
    let record = format!("{MARK}\norg.gnome.Nautilus\n");
    dock.seed_record(&record);
    dock.root.file("fail-write", "");
    assert!(dock.claim().unwrap_err().contains("exit status: 24"));
    assert_eq!(dock.pins(), STOCK);
    assert_eq!(fs::read_to_string(dock.record()).unwrap(), record);
}

#[test]
fn a_failed_dock_write_reports_a_failed_record_restore() {
    let dock = Dock::new(STOCK);
    dock.seed_record(&format!("{MARK}\norg.gnome.Nautilus\n"));
    dock.root.file("fail-write", "");
    dock.root.file("block-restore", "");

    let error = dock.claim().unwrap_err();
    assert_eq!(dock.pins(), STOCK);
    assert_eq!(
        fs::read_to_string(dock.dir().join("default-dock.txt.before-restore")).unwrap(),
        format!("{MARK}\nfolio\n")
    );
    assert!(
        error.starts_with("dock: omarchy-dock pinned could not finish (exit status: 24); could not restore undo record: "),
        "{error}"
    );
    assert!(error.contains(&format!("could not replace {}", dock.record().display())));
}

#[test]
fn a_landed_claim_with_a_helper_error_can_still_be_undone() {
    let dock = Dock::new(STOCK);
    dock.root.file("fail-after-write", "");
    assert!(dock.claim().unwrap_err().contains("exit status: 25"));
    assert_eq!(dock.pins(), STOCK.replacen("folio", FLEA_DOCK_ID, 1));

    fs::remove_file(dock.root.join("fail-after-write")).unwrap();
    dock.release().unwrap();
    assert_eq!(dock.pins(), STOCK);
    assert!(!dock.record().exists());
}

#[test]
fn concurrent_claims_leave_one_undo_record() {
    let dock = Dock::new(STOCK);
    std::thread::scope(|scope| {
        let other = scope.spawn(|| dock.claim().unwrap());
        let result = [dock.claim().unwrap(), other.join().unwrap()];
        assert!(result.iter().any(|line| line == ALREADY_PINNED));
        assert!(result
            .iter()
            .any(|line| line.ends_with("pinned in place of folio")));
    });
    assert_eq!(dock.calls().matches("write\n").count(), 1);
    dock.release().unwrap();
    assert_eq!(dock.pins(), STOCK);
}

#[test]
fn expired_deadline_and_slow_or_noisy_dock_helper_are_bounded() {
    let dir = TestDir::new("omarchy-dock-bounded");
    let marker = dir.join("spawned");
    let expired = dir.script("expired", &format!("#!/bin/sh\n: > '{}'\n", marker.display()));
    let mut rem = DOCK_STDERR_FORWARD_MAX;
    let err = run_before(&expired, "pinned", &[], Instant::now(), &mut rem).unwrap_err();
    assert!(err.contains("timed out"), "{err}");
    assert!(!marker.exists());

    let pid_file = dir.join("child.pid");
    let slow = dir.script(
        "slow",
        &format!("#!/bin/sh\nsleep 30 >/dev/null 2>&1 & echo $! > '{}'\nwait\n", pid_file.display()),
    );
    let err = run_before(&slow, "pinned", &[], Instant::now() + Duration::from_millis(250), &mut rem).unwrap_err();
    assert!(err.contains("timed out"), "{err}");
    let pid = fs::read_to_string(&pid_file).unwrap();
    let proc_path = Path::new("/proc").join(pid.trim());
    let wait = Instant::now();
    while proc_path.exists() && wait.elapsed() < Duration::from_secs(1) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!proc_path.exists());

    let noisy = dir.script("noisy", "#!/bin/sh\nhead -c 20000 /dev/zero | tr '\\0' 'D' >&2\nexit 1\n");
    let err = run_before(&noisy, "pinned", &[], Instant::now() + Duration::from_secs(5), &mut rem).unwrap_err();
    assert!(err.contains("exceeded limit"), "{err}");
}

#[test]
fn held_state_lock_fails_within_deadline_without_mutating_state() {
    let dock = Dock::new("com.thisisgm.flea\n");
    let record = format!("{MARK}\nfolio\n");
    dock.seed_record(&record);
    let held = File::options()
        .custom_flags(crate::oflags::O_DIRECTORY)
        .read(true)
        .open(dock.dir())
        .unwrap();
    held.lock().unwrap();
    let start = Instant::now();
    let dl = start + Duration::from_millis(120);
    let err = release_with_before(&dock.program, &dock.dir(), dl).unwrap_err();
    assert!(start.elapsed() < Duration::from_secs(1), "{:?}", start.elapsed());
    assert!(err.contains("could not be locked") && err.contains("state lock"), "{err}");
    assert_eq!(fs::read_to_string(dock.record()).unwrap(), record);
    assert!(dock.calls().is_empty());
    drop(held);
}
