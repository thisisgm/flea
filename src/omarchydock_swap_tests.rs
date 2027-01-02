use super::*;
use crate::backend::testdir::TestDir;
use std::process::Command;

const SWAP_ENV_CHILD: &str = "defaults::omarchydock::swap_tests::isolated_omarchy_path_claim";

const SWAP_FAKE_DOCK: &str = r#"#!/bin/sh
set -eu
root=${0%/*}
verb=$1
shift
case "$verb:$#" in
    pinned:0)
        test ! -e "$root/fail-read" || exit 23
        if test -e "$root/block-promote"; then
            record="$root/state/flea/default-dock.txt"
            /bin/mv "$record" "$record.before-promote"
            /bin/mkdir "$record"
        fi
        if test -e "$root/replace-record-on-read"; then
            record="$root/state/flea/default-dock.txt"
            /bin/mv "$record" "$record.before-promote"
            /bin/cp "$root/replace-record-on-read" "$record"
        fi
        if test -e "$root/symlink-record-on-read"; then
            record="$root/state/flea/default-dock.txt"
            /bin/mv "$record" "$record.before-promote"
            /bin/ln -s "$root/symlink-target" "$record"
        fi
        printf 'read\n' >> "$root/calls"
        /bin/cat "$root/pins"
        ;;
    pinned:*)
        printf 'write\n' >> "$root/calls"
        test ! -e "$root/fail-write" || exit 24
        test ! -e "$root/ignore-write" || exit 0
        if test -e "$root/stall-before-write"; then
            /bin/sleep 30
        fi
        if test -e "$root/drop-only-folio"; then
            printf 'chrome\ncom.thisisgm.flea\n' > "$root/pins.tmp"
            /bin/mv "$root/pins.tmp" "$root/pins"
        elif test -e "$root/duplicate-flea"; then
            printf 'com.thisisgm.flea\nchrome\ncom.thisisgm.flea\n' > "$root/pins.tmp"
            /bin/mv "$root/pins.tmp" "$root/pins"
        else
            printf '%s\n' "$@" > "$root/pins.tmp"
            /bin/mv "$root/pins.tmp" "$root/pins"
        fi
        if test -e "$root/replace-record-on-write"; then
            record="$root/state/flea/default-dock.txt"
            /bin/mv "$record" "$record.before-cleanup"
            /bin/cp "$root/replace-record-on-write" "$record"
        fi
        if test -e "$root/fail-read-after-write"; then
            : > "$root/fail-read"
        fi
        if test -e "$root/stall-after-write"; then
            /bin/sleep 30
        fi
        ;;
    *) exit 2 ;;
esac
"#;

pub(super) struct SwapDock {
    pub(super) root: TestDir,
    program: PathBuf,
}

impl SwapDock {
    pub(super) fn new(pins: &str) -> Self {
        let root = TestDir::new("omarchy-dock-swap");
        root.file("pins", pins);
        root.file("calls", "");
        let program = root.script("omarchy-dock", SWAP_FAKE_DOCK);
        Self { root, program }
    }

    pub(super) fn dir(&self) -> PathBuf {
        self.root.join("state/flea")
    }

    pub(super) fn record(&self) -> PathBuf {
        self.dir().join(RECORD)
    }

    pub(super) fn claim(&self) -> Result<String, String> {
        claim_with(&self.program, || Ok(self.dir()))
    }

    pub(super) fn claim_after_first_create(
        &self,
        hook: impl FnMut(&Path) + 'static,
    ) -> Result<String, String> {
        let _guard = record::on_after_create_publish(hook);
        self.claim()
    }

    pub(super) fn claim_within(&self, budget: Duration) -> Result<String, String> {
        claim_with_before(&self.program, || Ok(self.dir()), Instant::now() + budget)
    }

    pub(super) fn seed_record(&self, text: &str) {
        self.root.dir("state/flea");
        self.root.file("state/flea/default-dock.txt", text);
    }

    pub(super) fn release(&self) -> Result<String, String> {
        release_with(&self.program, &self.dir())
    }

    pub(super) fn pins(&self) -> String {
        fs::read_to_string(self.root.join("pins")).unwrap()
    }

    pub(super) fn calls(&self) -> String {
        fs::read_to_string(self.root.join("calls")).unwrap()
    }
}

#[test]
fn co_pinned_folio_and_flea_swaps_deduplicates_idempotent_and_undoes() {
    let dock = SwapDock::new("folio\nchrome\ncom.thisisgm.flea\n");
    assert_eq!(
        dock.claim().unwrap(),
        "dock: com.thisisgm.flea pinned in place of folio"
    );
    assert_eq!(dock.pins(), "com.thisisgm.flea\nchrome\n");
    let expected_record = format!("{MARK}\nfolio\n{NO_LEGACY_ICON}\n");
    assert_eq!(fs::read_to_string(dock.record()).unwrap(), expected_record);
    assert_eq!(dock.calls().matches("write\n").count(), 1);

    // Repeating claim is idempotent and does not rewrite dock or record.
    let before = fs::metadata(dock.record()).unwrap().modified().unwrap();
    assert_eq!(dock.claim().unwrap(), ALREADY_PINNED);
    assert_eq!(dock.pins(), "com.thisisgm.flea\nchrome\n");
    assert_eq!(
        fs::metadata(dock.record()).unwrap().modified().unwrap(),
        before
    );
    assert_eq!(dock.calls().matches("write\n").count(), 1);

    // Release restores folio cleanly in slot 0 and removes default-dock.txt.
    assert_eq!(
        dock.release().unwrap(),
        "dock: restored folio in place of com.thisisgm.flea"
    );
    assert_eq!(dock.pins(), "folio\nchrome\n");
    assert!(!dock.record().exists());
}

#[test]
fn co_pinned_flea_before_folio_places_flea_once_in_folder_slot() {
    let dock = SwapDock::new("com.thisisgm.flea.desktop\nchrome\nfolio\n");
    assert_eq!(
        dock.claim().unwrap(),
        "dock: com.thisisgm.flea pinned in place of folio"
    );
    assert_eq!(dock.pins(), "chrome\ncom.thisisgm.flea\n");
    assert_eq!(
        fs::read_to_string(dock.record()).unwrap(),
        format!("{MARK}\nfolio\n{NO_LEGACY_ICON}\n")
    );
    dock.release().unwrap();
    assert_eq!(dock.pins(), "chrome\nfolio\n");
    assert!(!dock.record().exists());
}

#[test]
fn folio_and_nautilus_are_both_removed_leaving_one_flea_in_slot_zero() {
    let dock = SwapDock::new("folio\norg.gnome.Nautilus\nchrome\n");
    assert_eq!(
        dock.claim().unwrap(),
        "dock: com.thisisgm.flea pinned in place of folio"
    );
    assert_eq!(dock.pins(), "com.thisisgm.flea\nchrome\n");
    assert_eq!(
        fs::read_to_string(dock.record()).unwrap(),
        format!("{MARK}\nfolio\n{NO_LEGACY_ICON}\n")
    );
    assert_eq!(dock.claim().unwrap(), ALREADY_PINNED);
    dock.release().unwrap();
    assert_eq!(dock.pins(), "folio\nchrome\n");
}

#[test]
fn co_pinned_failed_or_ignored_write_restores_undo_record() {
    for flag in ["fail-write", "ignore-write"] {
        let dock = SwapDock::new("folio\nchrome\ncom.thisisgm.flea\n");
        dock.root.file(flag, "");
        assert!(
            dock.claim().is_err(),
            "{flag} must fail when folio stays pinned"
        );
        assert_eq!(dock.pins(), "folio\nchrome\ncom.thisisgm.flea\n");
        assert!(
            !dock.record().exists(),
            "{flag} must not leave a stale record"
        );
    }

    let dock = SwapDock::new("folio\nchrome\ncom.thisisgm.flea\n");
    let previous = format!("{MARK}\norg.gnome.Nautilus\n");
    dock.seed_record(&previous);
    dock.root.file("fail-write", "");
    assert!(dock.claim().is_err());
    assert_eq!(fs::read_to_string(dock.record()).unwrap(), previous);
}

#[test]
fn co_pinned_partial_writes_fail_verification_without_claiming_personal_pin() {
    let previous = format!("{MARK}\norg.gnome.Nautilus\n");
    for (flag, expected_pins) in [
        ("drop-only-folio", "chrome\ncom.thisisgm.flea\n"),
        (
            "duplicate-flea",
            "com.thisisgm.flea\nchrome\ncom.thisisgm.flea\n",
        ),
    ] {
        // Without a prior record: verification fails and no record is left.
        let dock = SwapDock::new("folio\nchrome\ncom.thisisgm.flea\n");
        dock.root.file(flag, "");
        assert!(dock.claim().is_err(), "{flag} must fail exact verification");
        assert_eq!(dock.pins(), expected_pins);
        assert!(!dock.record().exists(), "{flag} must not claim ownership");

        // With a prior record: verification fails and preserves the prior record.
        let dock = SwapDock::new("folio\nchrome\ncom.thisisgm.flea\n");
        dock.seed_record(&previous);
        dock.root.file(flag, "");
        assert!(dock.claim().is_err(), "{flag} with prior record must fail");
        assert_eq!(dock.pins(), expected_pins);
        assert_eq!(fs::read_to_string(dock.record()).unwrap(), previous);
    }
}

#[test]
fn co_pinned_unconfirmed_timeouts_handle_no_write_and_write_with_and_without_prior_record() {
    let previous = format!("{MARK}\norg.gnome.Nautilus\n");
    let budget = Duration::from_millis(600);

    // 1. No prior record + no-write timeout: later release keeps personal Flea pin untouched.
    let dock = SwapDock::new("folio\nchrome\ncom.thisisgm.flea\n");
    dock.root.file("stall-before-write", "");
    assert!(dock.claim_within(budget).unwrap_err().contains("timed out"));
    assert!(
        dock.calls().contains("write\n"),
        "setter must have been entered before timing out"
    );
    assert_eq!(dock.pins(), "folio\nchrome\ncom.thisisgm.flea\n");
    fs::remove_file(dock.root.join("stall-before-write")).unwrap();
    assert_eq!(dock.release().unwrap(), NO_RECORD);
    assert_eq!(dock.pins(), "folio\nchrome\ncom.thisisgm.flea\n");
    assert!(!dock.record().exists());

    // 2. No prior record + write-then-timeout: later release restores folio cleanly.
    let dock = SwapDock::new("folio\nchrome\ncom.thisisgm.flea\n");
    dock.root.file("stall-after-write", "");
    assert!(dock.claim_within(budget).unwrap_err().contains("timed out"));
    assert!(dock.calls().contains("write\n"));
    assert_eq!(dock.pins(), "com.thisisgm.flea\nchrome\n");
    fs::remove_file(dock.root.join("stall-after-write")).unwrap();
    assert_eq!(
        dock.release().unwrap(),
        "dock: restored folio in place of com.thisisgm.flea"
    );
    assert_eq!(dock.pins(), "folio\nchrome\n");
    assert!(!dock.record().exists());

    // 3a. Prior record + no-write timeout: failed retry restores the prior ID with legacy-icon=none.
    let dock = SwapDock::new("folio\nchrome\ncom.thisisgm.flea\n");
    dock.seed_record(&previous);
    dock.root.file("stall-before-write", "");
    assert!(dock.claim_within(budget).unwrap_err().contains("timed out"));
    assert!(dock.calls().contains("write\n"));
    assert_eq!(dock.pins(), "folio\nchrome\ncom.thisisgm.flea\n");
    fs::remove_file(dock.root.join("stall-before-write")).unwrap();
    dock.root.file("fail-write", "");
    assert!(dock.claim().is_err());
    assert_eq!(
        fs::read_to_string(dock.record()).unwrap(),
        format!("{MARK}\norg.gnome.Nautilus\n{NO_LEGACY_ICON}\n")
    );

    // 3b. Prior record + no-write timeout: later release restores prior Nautilus, not deleting Flea for folio.
    let dock = SwapDock::new("folio\nchrome\ncom.thisisgm.flea\n");
    dock.seed_record(&previous);
    dock.root.file("stall-before-write", "");
    assert!(dock.claim_within(budget).unwrap_err().contains("timed out"));
    assert!(dock.calls().contains("write\n"));
    fs::remove_file(dock.root.join("stall-before-write")).unwrap();
    assert_eq!(
        dock.release().unwrap(),
        "dock: restored org.gnome.Nautilus in place of com.thisisgm.flea"
    );
    assert_eq!(dock.pins(), "folio\nchrome\norg.gnome.Nautilus\n");
    assert!(!dock.record().exists());

    // 4. Prior record + write-then-timeout: later release restores the newly replaced folio.
    let dock = SwapDock::new("folio\nchrome\ncom.thisisgm.flea\n");
    dock.seed_record(&previous);
    dock.root.file("stall-after-write", "");
    assert!(dock.claim_within(budget).unwrap_err().contains("timed out"));
    assert!(dock.calls().contains("write\n"));
    assert_eq!(dock.pins(), "com.thisisgm.flea\nchrome\n");
    fs::remove_file(dock.root.join("stall-after-write")).unwrap();
    assert_eq!(
        dock.release().unwrap(),
        "dock: restored folio in place of com.thisisgm.flea"
    );
    assert_eq!(dock.pins(), "folio\nchrome\n");
    assert!(!dock.record().exists());
}

#[test]
fn claim_and_release_supply_omarchy_path_fallback_under_set_u() {
    for mode in ["unset", "empty", "explicit"] {
        let dir = TestDir::new(&format!("omarchy-dock-env-{mode}"));
        let user_omarchy = dir.dir("home/.local/share/omarchy");
        let explicit_omarchy = dir.dir("custom-omarchy");
        dir.file("pins", "folio\nchrome\n");
        let seen_file = dir.join("seen-omarchy-path");
        let helper = dir.script(
            "omarchy-dock",
            r#"#!/bin/sh
set -eu
root=${0%/*}
test -n "$OMARCHY_PATH"
printf '%s\n' "$OMARCHY_PATH" >> "$root/seen-omarchy-path"
verb=$1
shift
case "$verb:$#" in
    pinned:0) /bin/cat "$root/pins" ;;
    pinned:*) printf '%s\n' "$@" > "$root/pins" ;;
    *) exit 2 ;;
esac
"#,
        );
        let mut child = Command::new(std::env::current_exe().unwrap());
        child
            .args(["--exact", SWAP_ENV_CHILD, "--nocapture"])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", dir.join("home"))
            .env("FLEA_DOCK_ENV_HELPER", &helper)
            .env("FLEA_DOCK_ENV_STATE", dir.join("state/flea"));
        if mode == "empty" {
            child.env("OMARCHY_PATH", "");
        } else if mode == "explicit" {
            child.env("OMARCHY_PATH", &explicit_omarchy);
        }
        let output = child.output().unwrap();
        assert!(
            output.status.success(),
            "{mode}: {}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let expected = if mode == "explicit" {
            explicit_omarchy
        } else {
            user_omarchy
        };
        let seen = fs::read_to_string(&seen_file).unwrap();
        assert!(!seen.is_empty());
        for line in seen.lines() {
            assert_eq!(line, expected.to_string_lossy(), "{mode}");
        }
    }
}

#[test]
fn isolated_omarchy_path_claim() {
    let Some(helper) = std::env::var_os("FLEA_DOCK_ENV_HELPER") else {
        return;
    };
    let state = PathBuf::from(std::env::var_os("FLEA_DOCK_ENV_STATE").unwrap());
    let program = Path::new(&helper);
    assert_eq!(
        claim_with(program, || Ok(state.clone())).unwrap(),
        "dock: com.thisisgm.flea pinned in place of folio"
    );
    assert_eq!(
        release_with(program, &state).unwrap(),
        "dock: restored folio in place of com.thisisgm.flea"
    );
}
