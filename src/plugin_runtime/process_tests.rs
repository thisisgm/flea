use super::{address_space_limit, Process, Stop};
use crate::backend::testdir::TestDir;
use crate::plugin_runtime::tests::{config, ECHO};
use std::{io, os::unix::process::CommandExt, process::Command};

#[test]
fn address_space_respects_inherited_hard_limit() {
    for (inherited, expected) in [
        (libc::RLIM_INFINITY, 4 << 30),
        (8 << 30, 4 << 30),
        (1 << 30, 1 << 30),
        (512 << 20, 512 << 20),
    ] {
        assert_eq!(address_space_limit(inherited), expected);
    }
}

#[test]
fn plugin_starts_under_a_one_gib_hard_limit() {
    const CHILD: &str = "FLEA_TEST_PLUGIN_LIMIT_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let dir = TestDir::new("plugin-as-limit");
        let config = config(&dir, ECHO);
        Process::start(&config, &Stop::new()).expect("plugin completes its ready handshake");
        return;
    }

    let test = concat!(module_path!(), "::plugin_starts_under_a_one_gib_hard_limit");
    let test = test.split_once("::").unwrap().1;
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", test])
        .env(CHILD, "1")
        .env("LC_ALL", "C");
    // SAFETY: Runs in the forked test child (preserving parallel tests' limits) and calls only async-signal-safe `setrlimit`.
    unsafe {
        command.pre_exec(|| {
            let limits = libc::rlimit {
                rlim_cur: 1 << 30,
                rlim_max: 1 << 30,
            };
            // SAFETY: `limits` is a valid initialized `libc::rlimit` struct.
            if libc::setrlimit(libc::RLIMIT_AS, &limits) != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let output = command.output().expect("start the limited test process");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "limited test process failed: {stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn list_accepts_ten_thousand_entries_at_the_byte_limit_and_keeps_the_next_line() {
    use crate::plugin_runtime::protocol;
    use std::time::{Duration, Instant};

    let dir = TestDir::new("plugin-list-size");
    let script = r#"#!/bin/sh
read hello
echo '{"op":"ready"}'
read list
cat listing
echo '{"op":"done"}'
"#;
    let mut line = String::from(r#"{"op":"list","entries":["#);
    for index in 0..protocol::MAX_ROWS {
        if index > 0 {
            line.push(',');
        }
        line.push_str(&format!(r#"{{"name":"entry{index}","kind":"file"}}"#));
    }
    line.push_str("]}");
    let mut bytes = line.into_bytes();
    bytes.resize(protocol::MAX_LIST_MESSAGE, b' ');
    bytes.push(b'\n');
    std::fs::write(dir.join("listing"), bytes).unwrap();
    let stop = Stop::new();
    let mut process = Process::start(&config(&dir, script), &stop).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let request = crate::jsondoc::parse(r#"{"op":"list","path":"/"}"#).unwrap();
    process.write(&request, deadline, &stop).unwrap();
    let (mut listing, size) = process.read("list", deadline, &stop).unwrap();
    assert_eq!(size, protocol::MAX_LIST_MESSAGE);
    assert!(protocol::response(&listing, "list").unwrap());
    let crate::jsondoc::Json::Obj(fields) = &mut listing else {
        panic!()
    };
    let crate::jsondoc::Json::Arr(entries) = &mut fields[1].1 else {
        panic!()
    };
    assert_eq!(entries.len(), 10_000);
    entries.push(crate::jsondoc::parse(r#"{"name":"extra","kind":"dir"}"#).unwrap());
    assert!(protocol::response(&listing, "list").is_err());
    let (done, _) = process.read("done", deadline, &stop).unwrap();
    assert!(protocol::response(&done, "done").unwrap());
}

#[test]
fn unterminated_plugin_lines_stop_at_the_operation_limit() {
    use crate::plugin_runtime::protocol;
    use std::time::{Duration, Instant};

    let dir = TestDir::new("plugin-overlong-frame");
    let script = "#!/bin/sh\nread hello\necho '{\"op\":\"ready\"}'\ncat /dev/zero\n";
    let config = config(&dir, script);
    let stop = Stop::new();
    for (op, limit) in [
        ("done", protocol::MAX_MESSAGE),
        ("list", protocol::MAX_LIST_MESSAGE),
    ] {
        let mut process = Process::start(&config, &stop).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        assert_eq!(
            process.read(op, deadline, &stop).unwrap_err(),
            format!("plugin message exceeds {limit} bytes")
        );
    }
}
