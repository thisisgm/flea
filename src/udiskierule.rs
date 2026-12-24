// flea --default's udiskie half: one rule in udiskie's user config stops its own passphrase prompt for a locked container only.
mod facts;
mod release;
pub use facts::{Config, Facts, inspect, inspect_in};

use crate::backend::regfile::{open_if_regular, open_if_regular_with_meta};
use crate::error::io_message;
use crate::oflags::O_NOFOLLOW;
use crate::userfile::{config_home, create_file};
use std::fs;
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const MARK: &str = "# Written by `flea --default`; `flea --default off` removes it.";
const PROGRAM: &str = "udiskie";
// Omarchy's helper runs `pkill -x udiskie`, then starts the command again in the background, so its exit status says nothing.
const RESTARTER: &str = "omarchy-restart-app";
// udiskie reads config.yml first and config.json only when there is no config.yml (udiskie/config.py).
const YAML: &str = "config.yml";
const JSON: &str = "config.json";
// The same rule as a key of a user's own config.json object.
const JSON_RULE: &str =
    r#""device_config": [{"is_crypto": true, "is_unlocked": false, "automount": false}]"#;
// The words that hand the restart to the user; Settings reads them from stdout, so both restart lines carry them.
pub const RESTART_YOURSELF: &str = "so restart it yourself: ";
const RESTART_WAIT: Duration = Duration::from_secs(5);
const RESTART_POLL: Duration = Duration::from_millis(50);

pub fn rule_text() -> String {
    format!(
        "{}\n# Flea asks for the passphrase itself, so udiskie no longer prompts for a locked drive; it still mounts what is unlocked.\ndevice_config:\n- is_crypto: true\n  is_unlocked: false\n  automount: false\n",
        MARK
    )
}

// What a claim or a release did to the config folder; only a change asks udiskie to read it again.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Changed(String),
    Unchanged(String),
}

// One running udiskie: its pid, its arguments after the script, and the config folder its own environment names.
pub struct Running {
    pid: u32,
    args: Vec<String>,
    config: Option<PathBuf>,
}

pub fn claim() -> Result<String, String> {
    let dir = config_home()?.join(PROGRAM);
    let running = readers(&dir);
    let installed = !running.is_empty() || on_path(PROGRAM);
    applied(claim_for(&dir, installed, &running)?, || restart(&running, RESTARTER, processes))
}

// Split from claim() so a test can answer for a box with no udiskie, or one started on another config.
fn claim_for(dir: &Path, installed: bool, running: &[Running]) -> Result<Outcome, String> {
    if !installed {
        return Ok(Outcome::Unchanged(format!(
            "{}: skipped, it is not installed, so nothing else asks for a drive's passphrase",
            PROGRAM
        )));
    }
    if let Some(other) = running.iter().find(|r| names_config(&r.args)) {
        return Ok(Outcome::Unchanged(format!(
            "{}: skipped, it runs as \"{}\", which reads no {}; add this rule to its own config instead:\n{}",
            PROGRAM,
            command_line(other),
            dir.join(YAML).display(),
            rule_body()
        )));
    }
    claim_in(dir)
}

pub fn release() -> Result<String, String> {
    let dir = config_home()?.join(PROGRAM);
    let running = readers(&dir);
    applied(release_in(&dir)?, || restart(&running, RESTARTER, processes))
}

// A udiskie that was stopped and did not come back is a failed step, so the Settings switch shows the line.
fn applied(outcome: Outcome, restart: impl FnOnce() -> Result<String, String>) -> Result<String, String> {
    match outcome {
        Outcome::Unchanged(line) => Ok(line),
        Outcome::Changed(line) => match restart() {
            Ok(tail) => Ok(format!("{}{}", line, tail)),
            Err(tail) => Err(format!("{}{}", line, tail)),
        },
    }
}

// The rule without its comment lines, which is what a user adds to a config file of their own.
fn rule_body() -> String {
    rule_text()
        .lines()
        .filter(|l| !l.starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n")
}

// Flea's file is identified by its whole text, so a line the user added makes it theirs.
pub fn claim_in(dir: &Path) -> Result<Outcome, String> {
    let path = dir.join(YAML);
    let want = rule_text();
    match held(&path) {
        Ok(held) if held == want.as_bytes() => Ok(Outcome::Unchanged(format!(
            "{}: already Flea's, in {}",
            PROGRAM,
            path.display()
        ))),
        Ok(held) if held.starts_with(MARK.as_bytes()) => Ok(Outcome::Unchanged(changed_since(&path))),
        Ok(_) => Ok(Outcome::Unchanged(left_alone(&path, &rule_body()))),
        // A linked config is the user's own, wherever it leads, as the release reads it.
        Err(_) if path.is_symlink() => Ok(Outcome::Unchanged(left_alone(&path, &rule_body()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // A new config.yml would hide the user's config.json from udiskie, so that file is theirs to change.
            let json = dir.join(JSON);
            if present(&json) {
                return Ok(Outcome::Unchanged(left_alone(&json, JSON_RULE)));
            }
            fs::create_dir_all(dir).map_err(|e| {
                format!("{} could not be created: {}", dir.display(), io_message(&e))
            })?;
            create_file(&path, &want)?;
            Ok(Outcome::Changed(format!(
                "{}: no passphrase prompt of its own for a locked drive, so Flea asks; written to {}",
                PROGRAM,
                path.display()
            )))
        }
        Err(e) => Err(format!(
            "{} could not be read: {}",
            path.display(),
            io_message(&e)
        )),
    }
}

// config.yml through one open that follows no link and waits on no fifo; one byte past the rule already tells the texts apart.
fn held(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    open_if_regular(path, O_NOFOLLOW)?
        .take(rule_text().len() as u64 + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

// A dangling link still holds the name, so it counts as there.
fn present(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

fn left_alone(path: &Path, rule: &str) -> String {
    format!(
        "{}: skipped, {} is already there and Flea did not write it, so it was left alone; add this rule to it yourself:\n{}",
        PROGRAM,
        path.display(),
        rule
    )
}

fn changed_since(path: &Path) -> String {
    format!(
        "{}: skipped, {} was changed after Flea wrote it, so it is yours now and was left alone",
        PROGRAM,
        path.display()
    )
}

// The claim only ever creates the file, so removing it is the whole undo.
pub fn release_in(dir: &Path) -> Result<Outcome, String> {
    release_in_with(dir, || {})
}

fn release_in_with(dir: &Path, before_remove: impl FnOnce()) -> Result<Outcome, String> {
    let path = dir.join(YAML);
    if path.symlink_metadata().is_ok_and(|meta| meta.is_symlink()) {
        return Ok(Outcome::Unchanged(left_config(&path)));
    }
    let (mut file, original) = match open_if_regular_with_meta(&path, O_NOFOLLOW) {
        Ok(opened) => opened,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Outcome::Unchanged(format!(
                "{}: nothing to undo, {} does not exist",
                PROGRAM,
                path.display()
            )));
        }
        Err(e) => {
            return Err(format!(
                "{} could not be read: {}",
                path.display(),
                io_message(&e)
            ));
        }
    };
    let mut text = String::new();
    file.read_to_string(&mut text)
        .map_err(|e| format!("{} could not be read: {}", path.display(), io_message(&e)))?;
    let want = rule_text();
    if text != want {
        return Ok(Outcome::Unchanged(if text.starts_with(MARK) {
            format!(
                "{}: skipped, {} was changed after Flea wrote it, so it was left alone; to get udiskie's own prompt back, remove the device_config entry Flea wrote if it is still there",
                PROGRAM,
                path.display()
            )
        } else {
            left_config(&path)
        }));
    }
    before_remove();
    if !release::remove_owned(dir, &path, &original, &want)? {
        return Ok(Outcome::Unchanged(changed_since(&path)));
    }
    // remove_dir refuses a folder that still holds anything, so a file of the user's keeps it.
    let pruned = if fs::remove_dir(dir).is_ok() {
        " and its folder"
    } else {
        ""
    };
    Ok(Outcome::Changed(format!(
        "{}: Flea's rule{} removed from {}, so udiskie prompts for a locked drive again",
        PROGRAM,
        pruned,
        path.display()
    )))
}

fn left_config(path: &Path) -> String {
    format!(
        "{}: nothing to undo, Flea did not write {}",
        PROGRAM,
        path.display()
    )
}

// -c FILE, --config=FILE and -C, --no-config all mean the default config.yml is never read (udiskie/cli.py).
pub fn names_config(args: &[String]) -> bool {
    args.iter().any(|a| {
        a == "--config"
            || a.starts_with("--config=")
            || a == "--no-config"
            || (a.starts_with("-c") && !a.starts_with("--"))
            || a == "-C"
    })
}

// /proc/<pid>/cmdline of a script started through its shebang: "/usr/bin/python\0/usr/bin/udiskie\0--automount\0".
pub fn udiskie_args(cmdline: &[u8]) -> Option<Vec<String>> {
    let words: Vec<String> = cmdline
        .split(|b| *b == 0)
        .filter(|w| !w.is_empty())
        .map(|w| String::from_utf8_lossy(w).into_owned())
        .collect();
    let at = words
        .iter()
        .position(|w| Path::new(w).file_name().is_some_and(|n| n == PROGRAM))?;
    Some(words[at + 1..].to_vec())
}

// /proc/<pid>/environ: "HOME=/home/gm\0XDG_CONFIG_HOME=/home/gm/.config\0".
// An empty or missing XDG_CONFIG_HOME falls back to HOME/.config, as userfile::config_home() reads it.
pub fn config_of(environ: &[u8]) -> Option<PathBuf> {
    let value = |name: &str| {
        environ
            .split(|b| *b == 0)
            .find_map(|kv| {
                kv.strip_prefix(name.as_bytes())
                    .and_then(|rest| rest.strip_prefix(b"="))
            })
            .filter(|v| !v.is_empty())
            .map(|v| PathBuf::from(String::from_utf8_lossy(v).into_owned()))
    };
    value("XDG_CONFIG_HOME")
        .or_else(|| value("HOME").map(|h| h.join(".config")))
        .map(|c| c.join(PROGRAM))
}

// Every udiskie of this user that reads `dir`; a udiskie under another HOME, a test's or another login's, is never touched.
fn readers(dir: &Path) -> Vec<Running> {
    processes()
        .into_iter()
        .filter(|r| r.config.as_deref() == Some(dir))
        .collect()
}

fn processes() -> Vec<Running> {
    let Ok(me) = fs::metadata("/proc/self").map(|m| m.uid()) else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        let proc_dir = entry.path();
        if !fs::metadata(&proc_dir).is_ok_and(|m| m.uid() == me)
            || !fs::read_to_string(proc_dir.join("comm")).is_ok_and(|c| c.trim_end() == PROGRAM)
        {
            continue;
        }
        let Some(args) = fs::read(proc_dir.join("cmdline"))
            .ok()
            .and_then(|c| udiskie_args(&c))
        else {
            continue;
        };
        let config = fs::read(proc_dir.join("environ"))
            .ok()
            .and_then(|e| config_of(&e));
        found.push(Running { pid, args, config });
    }
    found
}

fn on_path(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(program).is_file()))
}

fn command_line(running: &Running) -> String {
    std::iter::once(PROGRAM)
        .chain(running.args.iter().map(String::as_str))
        .collect::<Vec<_>>()
        .join(" ")
}

// pkill -x would also stop a udiskie that reads another config, which this step leaves running.
fn another_udiskie(readers: &[u32], all: &[Running]) -> bool {
    all.iter().any(|r| !readers.contains(&r.pid))
}

// udiskie reads its config once, at startup, so a running one is started again with its own arguments.
// The helper and the process list are passed in, so a test never sees the udiskie its user runs.
fn restart(running: &[Running], helper: &str, processes: impl Fn() -> Vec<Running>) -> Result<String, String> {
    let Some(first) = running.first() else {
        return Ok(String::new());
    };
    let before: Vec<u32> = running.iter().map(|r| r.pid).collect();
    if another_udiskie(&before, &processes()) || !on_path(helper) {
        return Ok(format!(
            ". udiskie reads its config when it starts, {}{}",
            RESTART_YOURSELF,
            command_line(first)
        ));
    }
    // status() fails only before the helper runs, so nothing was stopped.
    if let Err(e) = Command::new(helper)
        .arg(PROGRAM)
        .args(&first.args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
    {
        return Ok(format!(
            ". {} could not be started ({}). udiskie reads its config when it starts, {}{}",
            helper,
            io_message(&e),
            RESTART_YOURSELF,
            command_line(first)
        ));
    }
    let dir = first.config.clone();
    let deadline = Instant::now() + RESTART_WAIT;
    while Instant::now() < deadline {
        if processes()
            .iter()
            .any(|r| r.config == dir && !before.contains(&r.pid))
        {
            return Ok(", and udiskie restarted".to_string());
        }
        std::thread::sleep(RESTART_POLL);
    }
    Err(format!(
        ". udiskie did not come back from {}, so start it again: {}",
        helper,
        command_line(first)
    ))
}

#[cfg(test)]
#[path = "udiskierule_tests.rs"]
mod tests;
