use super::*;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn terminal_action_probes_once_and_launches_every_literal_selection() {
    terminal_action_batch(false);
}

#[test]
fn answering_terminal_probe_uses_each_directory_once() {
    terminal_action_batch(true);
}

fn terminal_action_batch(answer: bool) {
    const CHILD: &str = "FLEA_TEST_TERMINAL_BATCH";
    let Some(root) = std::env::var_os(CHILD).map(PathBuf::from) else {
        let fixture = TestDir::new("actions-terminal-batch");
        fixture.script(
            "xdg-terminal-exec",
            r#"#!/bin/sh
if [ "$1" = '--print-cmd=\0' ]; then
    printf '%s\n' "$2" >> "$0.probes"
    if [ "$FLEA_TEST_TERMINAL_ANSWER" = yes ]; then
        printf '%s\000--working-directory=%s' "${0%/*}/ghostty" "${2#--dir=}"
        exit 0
    fi
    exec /usr/bin/sleep 30
fi
printf '%s\000' "$@" > "$0.pending.$$"
/usr/bin/mv "$0.pending.$$" "$0.launch.$$"
"#,
        );
        fixture.script(
            "ghostty",
            r#"#!/bin/sh
printf '%s\000' "$@" > "$0.pending.$$"
/usr/bin/mv "$0.pending.$$" "$0.launch.$$"
"#,
        );
        let test = if answer {
            "answering_terminal_probe_uses_each_directory_once"
        } else {
            "terminal_action_probes_once_and_launches_every_literal_selection"
        };
        let (_, module) = module_path!().split_once("::").unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .arg("--exact")
            .arg(format!("{module}::{test}"))
            .env(
                "FLEA_TEST_TERMINAL_ANSWER",
                if answer { "yes" } else { "no" },
            )
            .env(CHILD, fixture.path())
            .env("PATH", fixture.path())
            .env("XDG_CONFIG_HOME", fixture.path())
            .output()
            .unwrap();
        assert!(
            output.status.success()
                && String::from_utf8_lossy(&output.stdout).contains("1 passed; 0 failed"),
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    };
    assert!(root.is_absolute() && root.join(".flea-test-sandbox").is_file());
    let config = root.join("flea/actions");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("inspect.toml"),
        r#"name="Inspect"
mime=["*/*"]
selection="many"
mode="terminal"
run=["/usr/bin/true", "{path}", "--label={name}"]
"#,
    )
    .unwrap();
    let first_dir = root.join("selected files");
    let second_dir = root.join("other files");
    for dir in [&first_dir, &second_dir] {
        std::fs::create_dir(dir).unwrap();
    }
    let paths = [
        first_dir.join("one ; $(date).txt"),
        first_dir.join("two 'single quotes'.txt"),
        first_dir.join("three\nlines.txt"),
        second_dir.join("four.txt"),
    ];
    for path in &paths {
        std::fs::write(path, "selected").unwrap();
    }
    let selection = paths
        .iter()
        .map(|path| format!("\"{}\"", escape(path.to_str().unwrap())))
        .collect::<Vec<_>>()
        .join(",");
    let (tx, rx) = std::sync::mpsc::channel();
    let mut ops = crate::backend::opsdispatch::Ops::new(tx.clone());
    request(
        format!(r#"{{"op":"run","id":42,"action":"action:inspect.toml","paths":[{selection}]}}"#),
        Arc::new(crate::backend::mime::Db::load()),
        tx,
    );
    let mut output = Vec::new();
    for _ in 0..2 {
        let reply = rx.recv_timeout(Duration::from_secs(6)).unwrap();
        crate::backend::opsdispatch::report_op(&mut output, &mut ops, reply);
    }
    assert_eq!(
        String::from_utf8(output).unwrap(),
        format!("{}\n", response(42, true, "")),
    );

    let (program, prefix, separator) = if answer {
        (
            "ghostty",
            "--working-directory=",
            "\0--gtk-single-instance=false\0-e",
        )
    } else {
        ("xdg-terminal-exec", "--dir=", "\0--")
    };
    let launch_prefix = format!("{program}.launch.");
    let mut expected: Vec<_> = paths
        .iter()
        .map(|path| {
            let dir = path.parent().unwrap().canonicalize().unwrap();
            format!(
                "{prefix}{}{separator}\0/usr/bin/true\0{}\0--label={}\0",
                dir.display(),
                path.display(),
                path.file_name().unwrap().to_str().unwrap(),
            )
            .into_bytes()
        })
        .collect();
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut launches = loop {
        let launches: Vec<_> = std::fs::read_dir(&root)
            .unwrap()
            .filter_map(|entry| {
                let entry = entry.unwrap();
                entry
                    .file_name()
                    .to_str()
                    .unwrap()
                    .starts_with(&launch_prefix)
                    .then(|| std::fs::read(entry.path()).unwrap())
            })
            .collect();
        if launches.len() >= paths.len() {
            break launches;
        }
        assert!(Instant::now() < deadline, "missing launch records");
        std::thread::sleep(Duration::from_millis(5));
    };
    expected.sort();
    launches.sort();
    assert_eq!(launches, expected);
    let expected_probes = [&first_dir, &second_dir][..if answer { 2 } else { 1 }]
        .iter()
        .map(|dir| format!("--dir={}\n", dir.canonicalize().unwrap().display()))
        .collect::<String>();
    assert_eq!(
        std::fs::read_to_string(root.join("xdg-terminal-exec.probes")).unwrap(),
        expected_probes
    );
}

#[test]
fn fallback_terminal_actions_reap_children_before_backend_exit() {
    const CHILD: &str = "FLEA_TEST_TERMINAL_REAPER_BACKEND";
    if std::env::var_os(CHILD).is_some() {
        std::process::exit(crate::backend::run::run());
    }

    let fixture = TestDir::new("actions-terminal-reaper");
    fixture.script(
        "xterm",
        r#"#!/bin/sh
printf '%s\n' "$$" >> "$0.pids"
if [ "$3" = "$FLEA_TEST_HELD_SELECTION" ]; then
    : > "$0.held"
    attempt=0
    while [ "$attempt" -lt 100 ]; do
        [ ! -f "$0.release" ] || exit 0
        /usr/bin/sleep 0.05
        attempt=$((attempt + 1))
    done
fi
exit 0
"#,
    );
    let actions = fixture.join("flea/actions");
    std::fs::create_dir_all(&actions).unwrap();
    let manifest = |args| {
        format!(
            "name=\"Inspect\"\nmime=[\"*/*\"]\nselection=\"many\"\nmode=\"terminal\"\nrun=[\"/usr/bin/true\",\"{{path}}\"{args}]\n"
        )
    };
    std::fs::write(actions.join("fast.toml"), manifest(String::new())).unwrap();
    let files = ["one", "two", "three", "four"].map(|name| fixture.file(name, "selected"));
    let held = fixture.file("held", "selected");

    // Linux caps each exec argument at 32 pages. Expansion crosses that cap only for the long path.
    let mut nested = fixture.path().to_path_buf();
    for _ in 0..8 {
        nested.push("a".repeat(240));
        fixture.assert_contains(&nested);
        std::fs::create_dir(&nested).unwrap();
    }
    let too_long = nested.join("selected.txt");
    std::fs::write(&too_long, "selected").unwrap();
    // SAFETY: sysconf reads a process constant without dereferencing pointers.
    let page = usize::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).unwrap();
    let repeats = 32 * page / too_long.as_os_str().len() + 1;
    let args = format!(",\"{}\"", "{path}".repeat(repeats));
    std::fs::write(actions.join("partial.toml"), manifest(args)).unwrap();

    let (_, module) = module_path!().split_once("::").unwrap();
    let mut backend = TestBackend(
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "--nocapture"])
            .arg(format!(
                "{module}::fallback_terminal_actions_reap_children_before_backend_exit"
            ))
            .env(CHILD, "1")
            .env("PATH", fixture.path())
            .env_remove("TERMINAL")
            .env("HOME", fixture.path())
            .env("XDG_CONFIG_HOME", fixture.path())
            .env("XDG_CACHE_HOME", fixture.path())
            .env("XDG_DATA_HOME", fixture.path())
            .env("XDG_RUNTIME_DIR", fixture.path())
            .env("FLEA_TEST_HELD_SELECTION", &held)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let (send, replies) = std::sync::mpsc::channel();
    let stdout = backend.0.stdout.take().unwrap();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if line.starts_with(r#"{"t":"actionstarted""#) && send.send(line).is_err() {
                break;
            }
        }
    });
    let mut input = backend.0.stdin.take().unwrap();
    let mut run_action = |id, manifest, paths: &[PathBuf]| {
        let selection = paths
            .iter()
            .map(|path| format!("\"{}\"", escape(path.to_str().unwrap())))
            .collect::<Vec<_>>()
            .join(",");
        writeln!(
            input,
            r#"{{"c":"actions","op":"run","id":{id},"action":"action:{manifest}.toml","paths":[{selection}]}}"#,
        )
        .unwrap();
        replies
            .recv_timeout(Duration::from_secs(15))
            .expect("actionstarted must arrive promptly")
    };

    let records = fixture.join("xterm.pids");
    let read_pids = || {
        std::fs::read_to_string(&records)
            .unwrap_or_default()
            .lines()
            .map(|pid| pid.parse::<u32>().unwrap())
            .collect::<Vec<_>>()
    };
    for id in 1..=3 {
        assert_eq!(run_action(id, "fast", &files), response(id, true, ""));
    }
    wait_for_terminal_test(|| read_pids().len() == 12, "missing launch records");
    let fast_pids = read_pids();
    let exited = |pid| !Path::new(&format!("/proc/{pid}")).exists();
    wait_for_terminal_test(
        || fast_pids.iter().copied().all(exited),
        "fast terminals must be reaped while the backend runs",
    );

    let error = std::io::Error::from_raw_os_error(libc::E2BIG).to_string();
    assert_eq!(
        run_action(4, "partial", &[held, too_long]),
        response(4, false, &error),
    );
    wait_for_terminal_test(|| read_pids().len() == 13, "missing partial launch record");
    let partial_pid = read_pids()[12];
    wait_for_terminal_test(
        || fixture.join("xterm.held").exists(),
        "terminal must wait for release",
    );
    assert!(
        !exited(partial_pid),
        "action replied before the held terminal exited"
    );
    let status_path = std::fs::read_dir(format!("/proc/{}/task", backend.0.id()))
        .unwrap()
        .map(|task| task.unwrap().path())
        .find(|path| {
            std::fs::read_to_string(path.join("comm")).is_ok_and(|name| name == "flea-terminal-r\n")
        })
        .unwrap()
        .join("status");
    // Sample input: "voluntary_ctxt_switches:\t6".
    let switches = || {
        std::fs::read_to_string(&status_path)
            .unwrap()
            .lines()
            .find_map(|line| line.strip_prefix("voluntary_ctxt_switches:"))
            .unwrap()
            .trim()
            .parse::<u64>()
            .unwrap()
    };
    // Allow the registration wake to settle before measuring the held terminal.
    let settle = Instant::now() + Duration::from_secs(2);
    let mut before = switches();
    let mut stable = 0;
    while stable < 2 && Instant::now() < settle {
        std::thread::sleep(Duration::from_millis(100));
        let now = switches();
        stable = if now == before { stable + 1 } else { 0 };
        before = now;
    }
    assert_eq!(stable, 2, "the terminal reaper never settled");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(switches(), before, "the reaper woke for an idle terminal");
    assert!(!exited(partial_pid));
    fixture.file("xterm.release", "release");
    wait_for_terminal_test(
        || exited(partial_pid),
        "terminal started before a spawn failure must be reaped",
    );
    assert!(
        backend.0.try_wait().unwrap().is_none(),
        "backend stayed alive"
    );
}

fn wait_for_terminal_test(mut predicate: impl FnMut() -> bool, message: &str) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !predicate() {
        assert!(Instant::now() < deadline, "{message}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

struct TestBackend(Child);

impl Drop for TestBackend {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
