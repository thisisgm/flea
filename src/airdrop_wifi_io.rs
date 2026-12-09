//! Process and logging adapters for AirDrop Wi-Fi restoration.
use crate::ui_logic_send_share::airdrop_wifi::{note_with, restore_until, Connection, Ran};
use std::io::{self, Write};
use std::process::{Command, Stdio};

// Every try goes to stdout, which the handback points at Flea's own stderr; a closed stdout loses the line, never the run.
fn log(line: &str) {
    let _ = writeln!(io::stdout().lock(), "{line}");
}

// Wait for one call without input and capture its result.
pub fn call(argv: &[String]) -> Option<Ran> {
    let out = Command::new(&argv[0])
        .args(&argv[1..])
        .env("LC_ALL", "C.UTF-8")
        .env_remove("LANGUAGE")
        .stdin(Stdio::null())
        .output()
        .ok()?;
    Some(Ran {
        code: out.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    })
}

pub fn note() -> Vec<Connection> {
    note_with(&mut call)
}

pub fn restore(noted: &[Connection], cut: &mut dyn FnMut() -> bool) -> Vec<(Connection, String)> {
    restore_until(noted, &mut call, &mut std::thread::sleep, cut, &mut log)
}
