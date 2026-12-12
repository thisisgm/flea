use super::*;
use std::process::Command;
use std::time::{Duration, Instant};

#[test]
fn terminal_action_probes_once_and_launches_every_literal_selection() {
    const CHILD: &str = "FLEA_TEST_TERMINAL_BATCH";
    let Some(root) = std::env::var_os(CHILD).map(PathBuf::from) else {
        let fixture = TestDir::new("actions-terminal-batch");
        fixture.script(
            "xdg-terminal-exec",
            r#"#!/bin/sh
if [ "$1" = '--print-cmd=\0' ]; then
    printf '%s\n' "$2" >> "$0.probes"
    exec /usr/bin/sleep 30
fi
printf '%s\000' "$@" > "$0.pending.$$"
/usr/bin/mv "$0.pending.$$" "$0.launch.$$"
"#,
        );
        let (_, module) = module_path!().split_once("::").unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .arg("--exact")
            .arg(format!(
                "{module}::terminal_action_probes_once_and_launches_every_literal_selection"
            ))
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

    let mut expected: Vec<_> = paths
        .iter()
        .map(|path| {
            let dir = path.parent().unwrap().canonicalize().unwrap();
            format!(
                "--dir={}\0--\0/usr/bin/true\0{}\0--label={}\0",
                dir.display(),
                path.display(),
                path.file_name().unwrap().to_str().unwrap(),
            )
            .into_bytes()
        })
        .collect();
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut launches = loop {
        let launches: Vec<_> = std::fs::read_dir(&root)
            .unwrap()
            .filter_map(|entry| {
                let entry = entry.unwrap();
                entry
                    .file_name()
                    .to_str()
                    .unwrap()
                    .starts_with("xdg-terminal-exec.launch.")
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
    assert_eq!(
        std::fs::read_to_string(root.join("xdg-terminal-exec.probes")).unwrap(),
        format!("--dir={}\n", first_dir.canonicalize().unwrap().display())
    );
}
