use std::path::Path;

#[test]
fn app_scope_isolates_the_hardened_child_and_preserves_its_exit_code() {
    use std::os::unix::process::CommandExt;
    use std::process::Command;

    let mut child = flea::app_scope::command("/bin/sh", "scope-test");
    if child.get_program() == "/bin/sh"
        || !Command::new("systemctl")
            .args(["--user", "show", "--property=Version", "--value"])
            .output()
            .is_ok_and(|output| output.status.success())
    {
        eprintln!("skipped live app scope test: systemd user manager unavailable");
        return;
    }
    let fixture = crate::backend::testdir::TestDir::new("scope-live");
    child
        .args(["-c", "/bin/cat /proc/self/cgroup && pwd && exit 37"])
        .current_dir(fixture.path());
    super::prepare(&mut child);
    flea::runharden::harden(&mut child);
    child.process_group(0);
    let output = child.output().unwrap();
    assert_eq!(output.status.code(), Some(37), "{:?}", output);
    let stdout = String::from_utf8(output.stdout).unwrap();
    let (cgroup, cwd) = stdout.rsplit_once('\n').unwrap().0.rsplit_once('\n').unwrap();
    assert!(cgroup.lines().any(|line| {
        line.contains("/app.slice/app-flea-scope-test-") && line.ends_with(".scope")
    }), "{cgroup}");
    assert_eq!(Path::new(cwd), fixture.path());
    println!("live app scope verified: {cgroup}");

    let mut literal = flea::app_scope::command_with_args("/usr/bin/printf", "literal", ["%s", "${HOME}"]);
    assert_eq!(literal.get_program(), "/usr/bin/printf");
    let output = literal.output().unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"${HOME}");
}

use crate::backend::testdir::TestDir;
use std::io::{BufRead, BufReader};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::process::{Command, Output};
use std::time::Duration;

pub(crate) fn scope_fixture() -> Option<TestDir> {
    if !Path::new("/run/systemd/system").is_dir() {
        eprintln!("skipped app scope fixture: systemd host required");
        return None;
    }
    let fixture = TestDir::new("scope");
    fixture.dir("systemd");
    Some(fixture)
}

pub(crate) fn scope_child(fixture: &TestDir, test: &str) -> Command {
    let path = std::env::join_paths([fixture.path(), Path::new("/usr/bin"), Path::new("/bin")])
        .unwrap();
    let mut child = Command::new("timeout");
    child
        .arg("30")
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env("FLEA_TEST_SCOPE_ROOT", fixture.path())
        .env("XDG_RUNTIME_DIR", fixture.path())
        .env("XDG_DATA_HOME", fixture.path())
        .env("XDG_DATA_DIRS", fixture.path())
        .env_remove("FLEA_NO_SYSTEMD_SCOPE")
        .env("PATH", path);
    child
}

pub(crate) fn scope_root() -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os("FLEA_TEST_SCOPE_ROOT")?);
    assert!(path.is_absolute() && path.join(".flea-test-sandbox").is_file());
    Some(path)
}

pub(crate) fn assert_scope_child(output: Output) {
    assert!(
        output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

pub(crate) fn read_auth(stream: &UnixStream) -> Vec<u8> {
    stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let mut auth = Vec::new();
    BufReader::new(stream).read_until(b'\n', &mut auth).unwrap();
    auth
}

pub(crate) fn batch_targets(root: &Path) -> Vec<PathBuf> {
    (0..8).map(|n| root.join(format!("item {n}.txt"))).collect()
}

pub(crate) fn silent_batch(test: &str, setup: impl FnOnce(&TestDir)) {
    let Some(fixture) = scope_fixture() else { return };
    for path in batch_targets(fixture.path()) {
        std::fs::write(path, "plain text").unwrap();
    }
    fixture.script("systemd-run", "#!/bin/sh\nexit 42\n");
    setup(&fixture);
    let socket = fixture.join("systemd/private");
    let manager = UnixListener::bind(&socket).unwrap();
    let server = std::thread::spawn(move || {
        let mut probes = Vec::new();
        for stream in manager.incoming() {
            let stream = stream.unwrap();
            let auth = read_auth(&stream);
            if auth.is_empty() {
                break;
            }
            assert!(auth.starts_with(b"\0AUTH EXTERNAL ") && auth.ends_with(b"\r\n"));
            probes.push(stream);
        }
        probes.len()
    });
    let output = scope_child(&fixture, test).output();
    drop(UnixStream::connect(socket).unwrap());
    let probes = server.join().unwrap();
    assert_scope_child(output.unwrap());
    assert_eq!(probes, 2, "one failed probe per invocation, including the retry");
    let mut actual: Vec<_> = std::fs::read_to_string(fixture.join("launched"))
        .unwrap()
        .lines()
        .map(PathBuf::from)
        .collect();
    actual.sort();
    let mut expected: Vec<_> = (0..2).flat_map(|_| batch_targets(fixture.path())).collect();
    expected.sort();
    assert_eq!(actual, expected);
}

#[test]
fn open_selection_reuses_one_failed_probe_per_batch() {
    silent_batch("open::scope_tests::open_selection_batch_child", |fixture| {
        fixture.dir("applications");
        fixture.file(
            "applications/editor.desktop",
            "[Desktop Entry]\nType=Application\nName=Editor\nExec=/bin/true %f\n",
        );
        fixture.script("gio", r#"#!/bin/sh
case "$1" in
info) printf '  standard::content-type: text/plain\n';;
mime) printf "Default application for 'text/plain': editor.desktop\n\teditor.desktop\n";;
launch) printf '%s\n' "$3" >> "$FLEA_TEST_SCOPE_ROOT/launched";;
*) exit 1;;
esac
"#);
    });
}

#[test]
fn open_selection_batch_child() {
    let Some(root) = scope_root() else { return };
    let paths: Vec<_> = batch_targets(&root)
        .iter()
        .map(|path| path.to_str().unwrap().to_owned())
        .collect();
    for _ in 0..2 {
        assert_eq!(super::open_selected(&paths), 0);
    }
}
