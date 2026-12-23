//! Framing, command lines and executable discovery for the AirDrop CLI.
use super::{field, BROWSE_SECS, DOCTOR_TIMEOUT_SECS, PROGRAM, WINDOW_SECS};
use crate::jsondoc::{self, Json};

pub fn event(line: &str, kind: &str) -> Option<Json> {
    let doc = jsondoc::parse(line).ok()?;
    (field(&doc, "event") == kind).then_some(doc)
}

pub fn failure(line: &str) -> Option<(String, String)> {
    let doc = event(line, "failed")?;
    let code = match field(&doc, "code") {
        code @ ("declined"
        | "cancelled"
        | "timeout"
        | "no_radio"
        | "no_peer"
        | "contacts_rejected"
        | "wifi_restore_failed") => code,
        _ => "failed",
    };
    Some((code.into(), field(&doc, "reason").into()))
}

pub fn progress(line: &str) -> Option<(u64, u64)> {
    let doc = event(line, "progress")?;
    let count = |key| {
        let n = doc.get(key)?.as_f64()?;
        (n >= 0.0 && n.fract() == 0.0 && n < u64::MAX as f64).then_some(n as u64)
    };
    Some((count("bytes")?, count("total_bytes")?))
}

pub fn radio_is_up(line: &str) -> bool {
    event(line, "ready").is_some()
}

pub fn radio_end(line: &str) -> Option<String> {
    let doc = event(line, "radio_state")?;
    (field(&doc, "state") == "idle").then(|| field(&doc, "reason").into())
}

pub fn reason(stderr: &str) -> String {
    stderr
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix("flea-airdrop: "))
        .unwrap_or_default()
        .to_string()
}

// Discard overlong records while continuing to drain the pipe.
pub fn lines(input: impl std::io::Read, limit: usize, mut receive: impl FnMut(&str)) {
    use std::io::BufRead;
    let mut input = std::io::BufReader::new(input);
    let mut record = Vec::new();
    let mut overflow = false;
    while let Ok(bytes) = input.fill_buf() {
        if bytes.is_empty() {
            if !overflow && !record.is_empty() {
                receive(&String::from_utf8_lossy(&record));
            }
            break;
        }
        let end = bytes.iter().position(|byte| *byte == b'\n');
        let len = end.unwrap_or(bytes.len());
        if !overflow && record.len() + len <= limit {
            record.extend_from_slice(&bytes[..len]);
        } else {
            overflow = true;
        }
        input.consume(len + usize::from(end.is_some()));
        if end.is_some() {
            if !overflow {
                receive(&String::from_utf8_lossy(&record));
            }
            record.clear();
            overflow = false;
        }
    }
}

// The CLI caps each transfer's items, but paths and names can still span more than one pipe buffer.
pub const EVENT_LIMIT: usize = 1024 * 1024;
pub const DIAGNOSTIC_LIMIT: usize = 4096;

pub fn discover() -> Option<String> {
    use crate::bytename::ExactText as _;
    use std::path::Path;
    let exe = crate::install_paths::current_exe().or_else(|| std::env::current_exe().ok());
    resolve(exe.as_deref(), std::env::var_os("PATH").as_deref())
        .or_else(|| {
            ["/usr/local/bin/flea-airdrop", "/usr/bin/flea-airdrop"]
                .iter()
                .find_map(|p| crate::runtime_program::find_in(std::ffi::OsStr::new(p), None))
        })
        .map(|found| Path::new(&found).exact_text().into_owned())
}

pub fn resolve(
    exe: Option<&std::path::Path>,
    path: Option<&std::ffi::OsStr>,
) -> Option<std::path::PathBuf> {
    use std::ffi::OsStr;
    let canonical = exe.and_then(|current| current.canonicalize().ok());
    let candidates = exe.into_iter().chain(
        canonical
            .as_deref()
            .filter(|resolved| Some(*resolved) != exe),
    );
    for candidate in candidates {
        let Some(dir) = candidate.parent() else {
            continue;
        };
        if let Some(found) = crate::runtime_program::find_in(dir.join(PROGRAM).as_os_str(), None) {
            return Some(found);
        }
        // Standalone 0.5.2's updater misplaced flea-airdrop into share/flea/.
        if let Some(prefix) = dir.parent()
            && let Some(found) = crate::runtime_program::find_in(
                prefix.join("share/flea").join(PROGRAM).as_os_str(),
                None,
            )
        {
            return Some(found);
        }
    }
    crate::runtime_program::find_in(OsStr::new(PROGRAM), path)
}

pub fn query_argv(program: &str, args: &[&str]) -> Vec<String> {
    // Stop waits for the receiver's 35-second teardown deadline.
    let seconds = if args == ["receive", "stop"] {
        40
    } else {
        DOCTOR_TIMEOUT_SECS
    };
    ["timeout", "--signal=KILL", &seconds.to_string(), program]
        .into_iter()
        .chain(args.iter().copied())
        .chain(["--json"])
        .map(String::from)
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub receiving: bool,
    // awdl0 is up in the kernel whoever holds it, so a browse or a send takes no Wi-Fi away.
    pub radio_on: bool,
    pub audience: &'static str,
    pub dir: String,
    pub configured_dir: String,
    pub name: String,
}

pub fn status(line: &str) -> Option<Status> {
    let doc = event(line.trim(), "status")?;
    Some(Status {
        receiving: doc.get("receiving").and_then(Json::as_bool)?,
        // The userspace radio is up only for a lease, perhaps this window's own browse as it exits.
        radio_on: field(&doc, "radio") == "on" && field(&doc, "backend") != "userspace",
        audience: if field(&doc, "audience") == "contacts" {
            "contacts"
        } else {
            "everyone"
        },
        dir: field(&doc, "dir").into(),
        configured_dir: field(&doc, "configured_dir").into(),
        name: field(&doc, "name").into(),
    })
}

pub fn radio_argv(program: &str) -> Vec<String> {
    [
        program,
        "radio",
        "up",
        "--json",
        "--for",
        &WINDOW_SECS.to_string(),
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

pub fn receive_argv(program: &str, folder: &str, audience: Option<&str>) -> Vec<String> {
    // The radio's lease ends reception first. This timeout also covers native fallback.
    [
        "timeout",
        "--kill-after=35",
        &WINDOW_SECS.to_string(),
        program,
        "receive",
        "--json",
        "--dir",
        folder,
    ]
    .into_iter()
    .chain(audience.into_iter().flat_map(|mode| ["--audience", mode]))
    .map(String::from)
    .collect()
}

pub fn browse_argv(program: &str) -> Vec<String> {
    [
        program,
        "browse",
        "--json",
        "--seconds",
        &BROWSE_SECS.to_string(),
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

pub fn send_argv(program: &str, peer: &str, paths: &[String]) -> Vec<String> {
    let mut argv: Vec<_> = [program, "send", "--json", "--to", peer, "--"]
        .into_iter()
        .map(String::from)
        .collect();
    argv.extend(paths.iter().cloned());
    argv
}
