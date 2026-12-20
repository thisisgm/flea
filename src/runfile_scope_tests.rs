use super::*;

#[test]
fn run_and_terminal_keep_their_direct_contracts_with_a_scope_runner_on_path() {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    use std::process::Command;

    let dir = crate::backend::testdir::TestDir::new("runfile-scope");
    let runtime = dir.dir("runtime");
    let listener = UnixListener::bind(dir.dir("runtime/systemd").join("private")).unwrap();
    let manager = Path::new("/run/systemd/system").is_dir().then(|| {
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            BufReader::new(&stream)
                .read_until(b'\n', &mut Vec::new())
                .unwrap();
            stream
                .write_all(b"OK 0123456789abcdef0123456789abcdef\r\n")
                .unwrap();
        })
    });
    let bin = dir.dir("bin");
    dir.script("bin/systemd-run", "#!/bin/sh\nexit 0\n");
    dir.script("bin/xdg-terminal-exec", "#!/bin/sh\nexit 0\n");
    let script = write(&dir, "tool.sh", b"#!/nonexistent/interpreter\n", 0o755);
    for opt_out in ["0", "1"] {
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "runfile_scope_contract_helper"])
            .env("PATH", &bin)
            .env("XDG_RUNTIME_DIR", &runtime)
            .env("FLEA_NO_SYSTEMD_SCOPE", opt_out)
            .env("FLEA_TEST_RUNFILE_SCOPE_SCRIPT", &script)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    if let Some(manager) = manager {
        manager.join().unwrap();
    }
}

#[test]
#[ignore]
fn runfile_scope_contract_helper() {
    let Ok(script) = std::env::var("FLEA_TEST_RUNFILE_SCOPE_SCRIPT") else {
        return;
    };
    if Path::new("/run/systemd/system").is_dir()
        && std::env::var_os("FLEA_NO_SYSTEMD_SCOPE").as_deref() == Some(std::ffi::OsStr::new("0"))
    {
        let probe = app_scope::command("xdg-terminal-exec", "test");
        assert_eq!(
            Path::new(probe.get_program()).file_name().unwrap(),
            "systemd-run"
        );
    }
    terminal_command_passes_the_directory_and_literal_program();
    let asked = crate::runid::capture(Path::new(&script)).unwrap();
    assert_eq!(run(&script, &asked), RUN_SPAWN);
}
