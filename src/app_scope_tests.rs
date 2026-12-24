use super::*;

fn command_in(program: &OsStr, label: &str, config: &Config<'_>) -> Command {
    super::command_in(program, label, config, &mut Batch::default())
}
use crate::backend::testdir::TestDir;
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixListener;
use std::thread::{self, JoinHandle};
use std::time::Duration;

#[path = "app_scope/socket_tests.rs"]
mod socket_tests;

struct Fixture {
    socket: UnixListener,
    socket_path: PathBuf,
    system: PathBuf,
    runtime: PathBuf,
    bin: PathBuf,
    runner: PathBuf,
    target: PathBuf,
    dir: TestDir,
}

impl Fixture {
    fn new() -> Self {
        let dir = TestDir::new("app-scope");
        let system = dir.dir("system");
        let runtime = dir.dir("runtime");
        let socket_path = dir.dir("runtime/systemd").join("private");
        let socket = UnixListener::bind(&socket_path).unwrap();
        let bin = dir.dir("bin");
        let runner = dir.script("bin/systemd-run", "#!/bin/sh\nshift 8\nexec \"$@\"\n");
        let target = dir.script("bin/test-app", "#!/bin/sh\nprintf '%s\\0' \"$@\"\n");
        Self {
            socket,
            socket_path,
            system,
            runtime,
            bin,
            runner,
            target,
            dir,
        }
    }

    fn config(&self) -> Config<'_> {
        Config {
            opt_out: None,
            system: &self.system,
            runtime_dir: Some(self.runtime.as_os_str()),
            path: Some(self.bin.as_os_str()),
            euid: self.socket_path.metadata().unwrap().uid(),
            probe_budget: Duration::from_secs(2),
        }
    }

    fn authenticate(&self, probes: usize) -> JoinHandle<()> {
        let listener = self.socket.try_clone().unwrap();
        let mut expected = b"\0AUTH EXTERNAL ".to_vec();
        for byte in self.config().euid.to_string().bytes() {
            write!(expected, "{byte:02x}").unwrap();
        }
        expected.extend_from_slice(b"\r\n");
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let handle = thread::spawn(move || {
            let _ = ready_tx.send(());
            for _ in 0..probes {
                let (mut stream, _) = listener.accept().unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                let mut request = Vec::new();
                BufReader::new(&stream).read_until(b'\n', &mut request).unwrap();
                assert_eq!(request, expected);
                stream.write_all(b"OK 0123456789abcdef0123456789abcdef\r\n").unwrap();
            }
        });
        ready_rx.recv().unwrap();
        handle
    }
}

fn direct(command: Command, program: &OsStr) {
    assert_eq!(command.get_program(), program);
    assert_eq!(command.get_args().count(), 0);
}

#[test]
fn names_are_bounded_ascii_slugs() {
    for (label, expected) in [
        ("Org.GNOME.Nautilus.desktop", "org.gnome.nautilus"),
        ("..-Hello  世界!! Home_-.", "hello-home_"),
        ("foo@bar+1", "foo-bar-1"),
        ("My  App.desktop", "my-app"),
        ("", "app"),
        (".desktop", "app"),
        (".../世界---", "app"),
    ] {
        assert_eq!(slug(label), expected);
    }
    assert_eq!(slug(&"A".repeat(120)), "a".repeat(48));
    assert_eq!(slug(&format!("{}..rest", "a".repeat(47))), "a".repeat(47));
    assert_eq!(
        label_from_path(Path::new("/opt/editor.desktop")),
        "editor.desktop"
    );
    assert_eq!(label_from_path(Path::new("/bin/editor.sh")), "editor.sh");
}

#[test]
fn concurrent_launches_get_unique_unit_names() {
    let label = "X".repeat(150);
    let names = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..4)
            .map(|_| scope.spawn(|| (0..128).map(|_| unit_name(&label)).collect::<Vec<_>>()))
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().unwrap())
            .collect::<std::collections::HashSet<_>>()
    });
    assert_eq!(names.len(), 512);
    assert!(names.iter().all(|unit| {
        let (name, suffix) = unit
            .strip_suffix(".scope")
            .unwrap()
            .rsplit_once('-')
            .unwrap();
        name == format!("app-flea-{}", "x".repeat(48))
            && suffix.len() == 40
            && suffix.bytes().all(|byte| byte.is_ascii_hexdigit())
    }));
}

#[test]
fn constructs_the_exact_scope_argv_and_runs_the_target() {
    let fixture = Fixture::new();
    let manager = fixture.authenticate(1);
    let mut child = command_in(OsStr::new("test-app"), "My App.desktop", &fixture.config());
    assert_eq!(child.get_program(), fixture.runner.as_os_str());
    let args: Vec<_> = child.get_args().collect();
    assert_eq!(
        &args[..5],
        [
            "--user",
            "--scope",
            "--quiet",
            "--collect",
            "--slice=app.slice"
        ]
    );
    let suffix = args[5]
        .to_str()
        .unwrap()
        .strip_prefix("--unit=app-flea-my-app-")
        .unwrap()
        .strip_suffix(".scope")
        .unwrap();
    assert!(suffix.bytes().all(|byte| byte.is_ascii_hexdigit()));
    assert_eq!(&args[6..], ["--description=Flea app", "--", "test-app"]);
    let non_utf8 = OsStr::from_bytes(b"raw-\xff");
    let output = child
        .args([OsStr::new("two words"), OsStr::new("-flag"), non_utf8])
        .env("PATH", &fixture.bin)
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"two words\0-flag\0raw-\xff\0");
    manager.join().unwrap();
}

#[test]
fn passes_an_ascii_description_with_non_utf8_target_and_arguments() {
    let fixture = Fixture::new();
    let manager = fixture.authenticate(1);
    let target = fixture.bin.join(OsStr::from_bytes(b"app-\xff"));
    std::fs::rename(&fixture.target, &target).unwrap();
    let arg = OsStr::from_bytes(b"arg-\xff");
    let mut child = command_with_args_in(
        target.as_os_str(),
        &label_from_path(&target),
        [arg],
        &fixture.config(),
        &mut Batch::default(),
    );
    assert_eq!(child.get_program(), fixture.runner.as_os_str());
    let description = child
        .get_args()
        .map(OsStrExt::as_bytes)
        .find_map(|arg| arg.strip_prefix(b"--description="))
        .expect("an explicit scope description");
    assert!(!description.is_empty() && description.is_ascii());
    let output = child.output().unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"arg-\xff\0");
    manager.join().unwrap();
}

#[test]
fn respects_the_opt_out_and_requires_a_systemd_system_directory() {
    let fixture = Fixture::new();
    let manager = fixture.authenticate(7);
    let target = fixture.target.as_os_str();
    let mut config = fixture.config();
    for opt_out in [
        None,
        Some(""),
        Some("0"),
        Some("false"),
        Some("no"),
        Some("off"),
        Some("00"),
    ] {
        config.opt_out = opt_out.map(OsStr::new);
        assert_eq!(
            command_in(target, "test", &config).get_program(),
            fixture.runner.as_os_str()
        );
    }
    for opt_out in ["1", "TrUe", "YES", "on"] {
        config.opt_out = Some(OsStr::new(opt_out));
        direct(command_in(target, "test", &config), target);
    }
    config.opt_out = None;
    let missing = fixture.dir.join("no-systemd");
    for system in [&missing, &fixture.target] {
        config.system = system;
        direct(command_in(target, "test", &config), target);
    }
    manager.join().unwrap();
}

#[test]
fn relative_path_entries_keep_the_child_directory_search() {
    let fixture = Fixture::new();
    let manager = fixture.authenticate(2);
    fixture
        .dir
        .script("omarchy", "#!/bin/sh\nprintf 'child\\n'\n");
    fixture
        .dir
        .script("bin/omarchy", "#!/bin/sh\nprintf 'bin\\n'\n");
    let cwd = fixture.dir.path();
    assert_ne!(std::env::current_dir().unwrap(), cwd);
    let program = OsStr::new("omarchy");
    for first in [".", ""] {
        let path = std::env::join_paths([Path::new(first), &fixture.bin]).unwrap();
        let config = Config {
            path: Some(&path),
            ..fixture.config()
        };
        let mut child = command_in(program, "agent", &config);
        assert_eq!(child.get_program(), program);
        let output = child.env("PATH", path).current_dir(cwd).output().unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, b"child\n");
    }

    for tail in [None, Some(Path::new("."))] {
        let path = std::env::join_paths([cwd, &fixture.bin].into_iter().chain(tail)).unwrap();
        let config = Config {
            path: Some(&path),
            ..fixture.config()
        };
        let mut child = command_in(program, "agent", &config);
        assert_eq!(child.get_program(), fixture.runner.as_os_str());
        let output = child.env("PATH", path).current_dir(cwd).output().unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, b"child\n");
    }
    manager.join().unwrap();
}

#[test]
fn relative_path_entries_cannot_supply_the_scope_runner() {
    const CHILD: &str = "FLEA_TEST_SCOPE_RUNNER_CWD";

    if std::env::var_os(CHILD).is_some() {
        let fixture = Fixture::new();
        let manager = fixture.authenticate(2);
        assert!(crate::runtime_program::executable(Path::new(
            "./systemd-run"
        )));
        for first in [".", ""] {
            let path = std::env::join_paths([Path::new(first), &fixture.bin]).unwrap();
            let config = Config {
                path: Some(&path),
                ..fixture.config()
            };
            let child = command_in(fixture.target.as_os_str(), "test", &config);
            assert_eq!(child.get_program(), fixture.runner.as_os_str());
        }
        manager.join().unwrap();
        return;
    }

    let cwd = TestDir::new("app-scope-cwd");
    cwd.script("systemd-run", "#!/bin/sh\nexit 1\n");
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "app_scope::tests::relative_path_entries_cannot_supply_the_scope_runner",
        ])
        .current_dir(cwd.path())
        .env(CHILD, "1")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed; 0 failed"));
}

#[test]
fn requires_a_socket_owned_by_the_effective_user() {
    let fixture = Fixture::new();
    let target = fixture.target.as_os_str();
    let mut config = fixture.config();
    let wrong_runtime = fixture.dir.dir("wrong-runtime");
    fixture.dir.dir("wrong-runtime/systemd");
    for runtime_dir in [None, Some(OsStr::new("")), Some(wrong_runtime.as_os_str())] {
        config.runtime_dir = runtime_dir;
        direct(command_in(target, "test", &config), target);
    }
    fixture
        .dir
        .file("wrong-runtime/systemd/private", "not a socket");
    direct(command_in(target, "test", &config), target);
    config.runtime_dir = Some(fixture.runtime.as_os_str());
    config.euid ^= 1;
    direct(command_in(target, "test", &config), target);
}

#[test]
fn rejects_a_stale_socket_and_a_symlink_to_a_live_socket() {
    let fixture = Fixture::new();
    let target = fixture.target.as_os_str();
    let mut config = fixture.config();
    let runtime = fixture.dir.dir("stale");
    let socket = fixture.dir.dir("stale/systemd").join("private");
    let listener = UnixListener::bind(&socket).unwrap();
    // Shutdown stops listening through every descriptor, including one a concurrent fork inherited.
    // SAFETY: `listener` owns a live bound socket descriptor for the duration of this call.
    assert_eq!(
        unsafe { libc::shutdown(listener.as_raw_fd(), libc::SHUT_RDWR) },
        0
    );
    drop(listener);
    config.runtime_dir = Some(runtime.as_os_str());
    direct(command_in(target, "test", &config), target);

    std::fs::remove_file(&socket).unwrap();
    std::os::unix::fs::symlink(&fixture.socket_path, &socket).unwrap();
    direct(command_in(target, "test", &config), target);
}

#[test]
fn requires_an_executable_systemd_run_on_path() {
    let fixture = Fixture::new();
    let target = fixture.target.as_os_str();
    let mut config = fixture.config();
    let empty = fixture.dir.dir("empty");
    let nonexec = fixture.dir.dir("nonexec");
    fixture
        .dir
        .executable("nonexec/systemd-run", b"#!/bin/sh\n", 0o600);
    let directory = fixture.dir.dir("directory");
    fixture.dir.dir("directory/systemd-run");
    for path in [None, Some(&empty), Some(&nonexec), Some(&directory)] {
        config.path = path.map(|path| path.as_os_str());
        direct(command_in(target, "test", &config), target);
    }
}

#[test]
fn missing_or_nonexecutable_targets_keep_direct_spawn_errors() {
    let fixture = Fixture::new();
    let config = fixture.config();
    let missing = OsStr::new("flea-missing-app-scope-test-executable");
    let mut child = command_in(missing, "test", &config);
    assert_eq!(child.get_program(), missing);
    assert_eq!(child.status().unwrap_err().kind(), ErrorKind::NotFound);
    let missing = fixture.dir.join("missing-target");
    let plain = fixture.dir.file("bin/nonexecutable", "plain file");
    let directory = fixture.dir.dir("bin/directory");
    for path in [missing, plain, directory] {
        direct(
            command_in(path.as_os_str(), "test", &config),
            path.as_os_str(),
        );
    }
    direct(
        command_in(OsStr::new("nonexecutable"), "test", &config),
        OsStr::new("nonexecutable"),
    );
}
