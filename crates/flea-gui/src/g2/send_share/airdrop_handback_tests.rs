use super::*;
use std::fs;
use std::os::unix::ffi::OsStringExt;
use std::process::{Child, Output};

#[path = "airdrop_recover_tests.rs"]
mod recovery;
#[path = "airdrop_handback_state_tests.rs"]
mod state;

const HOME: &str = "8d2c9f8e-1b4f-4d47-9a45-3b0c2a6f1e10";
const BODY: &str = "Wi-Fi did not reconnect.";
const CHILD_TEST: &str = "g2::send_share::airdrop_handback::tests::dispatch_child";
const CHILD_MODE: &str = "FLEA_TEST_HANDBACK_MODE";
const FIXTURE: &str = "FLEA_TEST_HANDBACK_ROOT";
const MARKER: &str = ".flea-handback-test";

fn words(all: &[&str]) -> Vec<String> {
    all.iter().map(|word| (*word).to_string()).collect()
}

#[test]
fn the_radio_runs_under_the_handback_with_its_own_argv_unchanged() {
    let radio = words(&["owly", "radio", "up", "--for", "600"]);
    assert_eq!(
        argv("/proc/self/exe", BODY, radio),
        [
            "/proc/self/exe",
            FLAG,
            BODY,
            "--",
            "owly",
            "radio",
            "up",
            "--for",
            "600"
        ]
    );
}

#[test]
fn a_radio_that_is_not_owlys_runs_as_it_is() {
    let omdrop = words(&["omdrop", "on"]);
    assert_eq!(argv("/proc/self/exe", BODY, omdrop.clone()), omdrop);
}

#[test]
fn only_a_whole_handback_request_is_taken() {
    assert_eq!(dispatch(&words(&["/home/gm/Pictures"])), None);
    assert_eq!(dispatch(&[]), None);
    assert_eq!(dispatch(&words(&[FLAG, "body"])), Some(2));
    assert_eq!(dispatch(&words(&[FLAG, "body", "--"])), Some(2));
    assert_eq!(dispatch(&words(&[FLAG, "body", "owly", "radio"])), Some(2));

    let fixture = Fixture::new();
    let output = fixture.run("whole", None);
    assert_eq!(output.status.code(), Some(23), "{output:?}");
}

#[test]
fn owlys_status_lines_and_warning_come_through_the_handback() {
    let fixture = Fixture::new();
    let status = "owly: the radio went down: expired";
    let warning = format!(
        "\u{1b}[33m WARN\u{1b}[0m \u{1b}[2mowly::wifi\u{1b}[0m\u{1b}[2m:\u{1b}[0m {HOME} didn't come back up on wlp3s0"
    );
    fixture.executable(
        "warns",
        &format!("#!/bin/sh\nprintf '%s\\n' \"{status}\" \"{warning}\" >&2\nexit 3\n"),
    );
    let mut forwarded = Vec::new();
    let (code, warned) = owly(
        &[fixture.path("warns").to_string_lossy().into_owned()],
        &mut forwarded,
    );
    assert_eq!(code, 3);
    assert_eq!(
        warned,
        [airdrop_wifi::Connection {
            uuid: HOME.into(),
            device: "wlp3s0".into()
        }]
    );
    let lines = format!("{status}\n{warning}\n");
    assert_eq!(forwarded, lines.as_bytes());
    let output = fixture.run("warns", None);
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert_eq!(output.stderr, format!("{lines}{OWLY_EXITED}3\n").as_bytes());

    fixture.executable("dies", "#!/bin/sh\nkill -TERM $$\n");
    assert_eq!(
        owly(
            &[fixture.path("dies").to_string_lossy().into_owned()],
            &mut forwarded
        ),
        (SIGNAL_EXIT_BASE + SIGTERM, Vec::new())
    );
    assert_eq!(
        owly(
            &[fixture.path("no-owly").to_string_lossy().into_owned()],
            &mut forwarded
        ),
        (NOT_RUN, Vec::new())
    );
    assert_eq!(CHILD.load(Ordering::SeqCst), 0);
}

#[test]
fn a_cut_without_a_runtime_dir_finishes_giving_wifi_back() {
    let fixture = Fixture::new();
    fixture.cut_requested(None);
    fixture.assert_restored();
}

#[test]
fn a_cut_with_a_failed_carry_write_finishes_giving_wifi_back() {
    let fixture = Fixture::new();
    fs::create_dir(fixture.path(CARRY_FILE)).unwrap();
    fixture.cut_requested(Some(&fixture.0));
    fixture.assert_restored();
}

#[test]
fn a_cut_with_a_failed_carry_write_shows_the_card_if_wifi_stays_down() {
    let fixture = Fixture::new();
    fs::create_dir(fixture.path(CARRY_FILE)).unwrap();
    fs::write(fixture.path("refuse"), "").unwrap();
    fixture.cut_requested(Some(&fixture.0));
    assert_eq!(fs::read_to_string(fixture.path(CARD_FILE)).unwrap(), "42\n");
    assert_eq!(
        fs::read_to_string(fixture.path("notice")).unwrap(),
        format!("{BODY}\n")
    );
}

#[test]
fn saving_the_notification_id_replaces_a_symlink_without_touching_its_target() {
    use std::os::unix::fs::{symlink, PermissionsExt};

    let fixture = Fixture::new();
    let target = fixture.path("existing");
    let card = fixture.path(CARD_FILE);
    fs::write(&target, "keep this\n").unwrap();
    symlink(&target, &card).unwrap();
    let output = fixture.run("card", Some(&fixture.0));
    assert!(output.status.success(), "{output:?}");
    assert_eq!(fs::read_to_string(&target).unwrap(), "keep this\n");
    assert_eq!(fs::read_to_string(&card).unwrap(), "42\n");
    let metadata = fs::symlink_metadata(&card).unwrap();
    assert!(metadata.is_file());
    assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
}

#[test]
fn a_cut_when_recovery_cannot_start_finishes_giving_wifi_back() {
    let fixture = Fixture::new();
    fs::remove_file(fixture.path("recover")).unwrap();
    fixture.cut_requested(Some(&fixture.0));
    fixture.assert_restored();
    assert!(!fixture.path(CARRY_FILE).exists());
}

#[test]
fn a_cut_with_no_replacement_restores_wifi_after_the_parent_has_exited() {
    let fixture = Fixture::new();
    let output = fixture
        .command("cut", Some(&fixture.0))
        .stdout(Stdio::piped())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    fixture.assert_restored();
    assert!(!fixture.path(CARRY_FILE).exists());
}

#[test]
fn receiving_on_then_off_restores_the_cancelled_replacements_carry() {
    use super::super::airdrop::{Act, AirDrop, Proc};
    use super::super::airdrop_shared::Seen;
    use flea::i18n::{I18n, Paths};
    use flea::ui_logic_send_share::airdrop::Readiness;

    let fixture = Fixture::new();
    let i18n = I18n::load(Paths {
        omarchy: fixture.path("omarchy"),
        language_file: fixture.path("language"),
        catalogs: Vec::new(),
    });
    let mut air = AirDrop::default();
    air.facts("owly");
    air.adapter.readiness = Readiness::Ready;
    let requests = air.turn_on("/downloads", &i18n, &Seen::default());
    let Act::Start(Proc::Radio, generation, _) = requests[0] else {
        panic!("expected the first radio");
    };
    fixture.executable(
        "owly",
        r#"#!/bin/sh
: > "$FLEA_TEST_HANDBACK_ROOT/active"
: > "$FLEA_TEST_HANDBACK_ROOT/radio-started"
exec sleep 15
"#,
    );
    let mut original = fixture
        .command("original", Some(&fixture.0))
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let started = fixture.wait_for("radio-started", Duration::ZERO);
    let first_off = air.turn_off();
    let stopped = started && first_off.contains(&Act::Stop(Proc::Radio));
    if stopped {
        send_signal(&original, SIGTERM);
    }
    let giving_back = stopped && fixture.wait_for("give-back-started", Duration::ZERO);
    let again = air.turn_on("/downloads", &i18n, &Seen::default());
    let cut_observed = giving_back && again.contains(&Act::CutShort) && {
        send_signal(&original, SIGUSR1);
        fixture.wait_for("cut-observed", Duration::ZERO)
    };
    let second_off = air.turn_off();
    let release = fs::write(fixture.path("continue-give-back"), "");
    if !stopped {
        original.kill().unwrap();
    }
    let status = original.wait().unwrap();
    drain_recovery(&mut original);
    release.unwrap();
    assert!(started);
    assert!(first_off.contains(&Act::Stop(Proc::Radio)));
    assert!(giving_back);
    assert!(again.contains(&Act::CutShort));
    assert!(cut_observed, "handback did not observe SIGUSR1");
    assert!(!second_off.iter().any(|act| matches!(
        act,
        Act::Stop(Proc::Radio) | Act::Start(Proc::Radio, ..) | Act::CutShort
    )));
    let code = status.code().unwrap();
    assert_eq!(code, SIGNAL_EXIT_BASE + SIGTERM);
    assert!(air
        .ended(Proc::Radio, generation, code, 0, &i18n)
        .is_empty());
    fixture.assert_restored();
    assert_eq!(fixture.up_modes(), "recover\n");
    assert!(!fixture.path(CARRY_FILE).exists());
}

fn send_signal(child: &Child, signal: i32) {
    let pid = i32::try_from(child.id()).unwrap();
    // SAFETY: the child is still unreaped, so its PID cannot have been reused.
    assert_eq!(unsafe { kill(pid, signal) }, 0);
}

fn drain_recovery(child: &mut Child) {
    // The detached recovery inherits stdout, so EOF marks the end of its restore.
    io::copy(&mut child.stdout.take().unwrap(), &mut io::sink()).unwrap();
}

// Each handback gets its own signal handlers and command lookup in a subprocess.
#[test]
fn dispatch_child() {
    let Ok(mode) = std::env::var(CHILD_MODE) else {
        return;
    };
    let root = PathBuf::from(std::env::var_os(FIXTURE).unwrap());
    let words = match mode.as_str() {
        "card" => {
            show_card(BODY, Some(&root.join(CARD_FILE)));
            return;
        }
        "recover" => words(&[RECOVER, BODY]),
        "whole" => words(&[FLAG, BODY, "--", "/bin/sh", "-c", "exit 23"]),
        "warns" => words(&[FLAG, BODY, "--", "warns"]),
        "cut" => words(&[FLAG, BODY, "--", "owly"]),
        "original" => {
            recovery::watch_cut(&root);
            words(&[FLAG, BODY, "--", "owly"])
        }
        "next" => words(&[FLAG, BODY, "--", "/bin/true"]),
        _ => panic!("unknown handback mode: {mode}"),
    };
    std::process::exit(dispatch_with(&words, &root.join("recover")).unwrap());
}

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let made = Command::new("mktemp")
            .arg("-d")
            .arg(std::env::temp_dir().join("flea-handback.XXXXXXXX"))
            .output()
            .unwrap();
        assert!(made.status.success());
        let mut path = made.stdout;
        assert_eq!(path.pop(), Some(b'\n'));
        let fixture = Self(PathBuf::from(std::ffi::OsString::from_vec(path)));
        assert!(fixture.0.is_absolute());
        fs::write(fixture.path(MARKER), "").unwrap();
        fs::write(
            fixture.path("up"),
            format!("{HOME}:802-11-wireless:wlp3s0:activated\n"),
        )
        .unwrap();
        fs::copy(fixture.path("up"), fixture.path("active")).unwrap();
        recovery::install_nmcli(&fixture);
        fixture.executable(
            "owly",
            r#"#!/bin/sh
: > "$FLEA_TEST_HANDBACK_ROOT/active"
kill -USR1 "$PPID"
"#,
        );
        fixture.executable(
            "notify-send",
            r#"#!/bin/sh
for last do :; done
printf '%s\n' "$last" >> "$FLEA_TEST_HANDBACK_ROOT/notice"
printf '42\n'
"#,
        );
        fixture.recovery_script("");
        fixture
    }

    fn recovery_script(&self, before: &str) {
        self.executable(
            "recover",
            &format!(
                r#"#!/bin/sh
{before}
export {CHILD_MODE}=recover
exec "$FLEA_TEST_HANDBACK_EXE" --exact {CHILD_TEST} --nocapture
"#
            ),
        );
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn executable(&self, name: &str, script: &str) {
        flea::executable_file::write(&self.path(name), script.as_bytes(), 0o755).unwrap();
    }

    fn command(&self, mode: &str, runtime: Option<&Path>) -> Command {
        let exe = std::env::current_exe().unwrap();
        let mut command = Command::new(&exe);
        command
            .args(["--exact", CHILD_TEST, "--nocapture"])
            .env(CHILD_MODE, mode)
            .env(FIXTURE, &self.0)
            .env("FLEA_TEST_HANDBACK_EXE", &exe)
            .env("PATH", format!("{}:/usr/bin:/bin", self.0.display()))
            .stdout(Stdio::null());
        if let Some(runtime) = runtime {
            command.env("XDG_RUNTIME_DIR", runtime);
        } else {
            command.env_remove("XDG_RUNTIME_DIR");
        }
        command
    }

    fn run(&self, mode: &str, runtime: Option<&Path>) -> Output {
        self.command(mode, runtime).output().unwrap()
    }

    fn cut_requested(&self, runtime: Option<&Path>) {
        let output = self.run("cut", runtime);
        assert!(output.status.success(), "{output:?}");
    }

    fn wait_for(&self, name: &str, start_delay: Duration) -> bool {
        let path = self.path(name);
        recovery::wait_until(start_delay, || path.exists())
    }

    fn up_modes(&self) -> String {
        fs::read_to_string(self.path("up-modes")).unwrap()
    }

    fn assert_restored(&self) {
        assert_eq!(
            fs::read(self.path("active")).unwrap(),
            fs::read(self.path("up")).unwrap()
        );
        assert!(!self.path("notice").exists());
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if self.0.is_absolute() && self.path(MARKER).is_file() {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}
