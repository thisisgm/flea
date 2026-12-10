// flea --default: the per-user steps pacman cannot own, see docs/install.md "Make Flea the default".
use crate::error::io_message;
use crate::hyprkeys;
use crate::udiskierule;
use crate::userfile::{config_home, create_file, data_file, data_home, read_text, replace_file};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[path = "defaults_bus.rs"]
mod bus;
#[path = "omarchydock.rs"]
mod omarchydock;

const MIMEAPPS_MAX: u64 = 1024 * 1024;

// The entry packaging/ installs; the desktop resolves the id to that file, so a missing file is a claim on nothing.
pub const DESKTOP_ID: &str = "com.thisisgm.flea.desktop";
// Directories only: the entry registers nothing else, and a file manager that takes image or archive types is a bad citizen.
const MIME: &str = "inode/directory";
// The bus name a desktop's "Show in folder" calls, which folio, nautilus, dolphin, thunar and nemo register for too.
const BUS_NAME: &str = "org.freedesktop.FileManager1";
// Flea's own packaged registration, read for its Exec so this never invents an install path.
const PACKAGED_SERVICE: &str = "dbus-1/services/com.thisisgm.flea.FileManager1.service";
// The provenance line, and the test for whether a file already there is Flea's to rewrite or remove.
const MARK: &str = "# Written by `flea --default`; `flea --default off` removes it.";

// Exit statuses: 2 is usage and 1 any other refusal; ui/js/MakeDefault.js finished() reads only 3, and 4 keeps an xdg-mime refusal apart from the rest.
pub const REFUSED: i32 = 1;
pub const EXIT_UNINSTALLED: i32 = 3;
pub const EXIT_XDG_MIME: i32 = 4;

// One refused half: the sentence it shows, and the exit status that stands for what kind of refusal it was.
pub struct Refusal {
    text: String,
    status: i32,
}

// A refusal no caller reads by kind is the generic one.
impl From<String> for Refusal {
    fn from(text: String) -> Refusal {
        Refusal { text, status: REFUSED }
    }
}

// flea --default
pub fn claim() -> i32 {
    claim_from(installed_entry())
}

// Split from claim() so a test can answer for a build that has no desktop entry.
fn claim_from(entry: Option<PathBuf>) -> i32 {
    if entry.is_none() {
        eprintln!(
            "flea: {} is not installed in any applications folder, so nothing was made the default. Install the package first.",
            DESKTOP_ID
        );
        return EXIT_UNINSTALLED;
    }
    report(
        claim_mime(),
        [
            claim_service(),
            hyprkeys::claim(),
            udiskierule::claim(),
            omarchydock::claim(),
        ],
    )
}

// flea --default off
pub fn release() -> i32 {
    report(
        release_mime(),
        [
            release_service(),
            hyprkeys::release(),
            udiskierule::release(),
            omarchydock::release(),
        ],
    )
}

// Each half stands on its own, so a failure in one still leaves the others' lines on screen.
fn report(mime: Result<String, Refusal>, rest: [Result<String, String>; 4]) -> i32 {
    let mut status = 0;
    for half in std::iter::once(mime).chain(rest.map(|r| r.map_err(Refusal::from))) {
        match half {
            Ok(line) => println!("{}", line),
            Err(refusal) => {
                eprintln!("flea: {}", refusal.text);
                // The first refusal names the kind, since the halves run in order and the first is the one the user fixes first.
                if status == 0 {
                    status = refusal.status;
                }
            }
        }
    }
    status
}

fn claim_mime() -> Result<String, Refusal> {
    let was = query_default()?;
    if was == DESKTOP_ID {
        return Ok(format!("{}: already {}", MIME, DESKTOP_ID));
    }
    xdg_mime(&["default", DESKTOP_ID, MIME])?;
    // xdg-mime exits 0 whatever it wrote, so the answer is read back rather than trusted.
    let now = query_default()?;
    if now != DESKTOP_ID {
        let desktops = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        if let Some(path) = config_home()
            .ok()
            .and_then(|dir| shadowing_mimeapps(&dir, &desktops, &now))
        {
            return Err(format!(
                "xdg-mime default exited 0 but {} still resolves to {}. {} defines it in [Default Applications] and takes precedence over mimeapps.list",
                MIME,
                handler_name(&now),
                path.display()
            )
            .into());
        }
        return Err(format!(
            "xdg-mime default exited 0 but {} still resolves to {}; the desktop skips an entry whose Exec is not on PATH, so check that flea is",
            MIME,
            handler_name(&now)
        )
        .into());
    }
    Ok(format!(
        "{}: {}, was {}; written to {} by xdg-mime",
        MIME,
        DESKTOP_ID,
        handler_name(&was),
        mimeapps_path()?.display()
    ))
}

fn release_mime() -> Result<String, Refusal> {
    let path = mimeapps_path()?;
    let text = match fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(format!("{}: nothing to undo, {} does not exist", MIME, path.display()));
        }
        Err(e) => return Err(format!("{} could not be read: {}", path.display(), io_message(&e)).into()),
    };
    let Some(without) = drop_default(&text, MIME, DESKTOP_ID) else {
        return Ok(format!("{}: nothing to undo, {} does not name {}", MIME, path.display(), DESKTOP_ID));
    };
    replace_file(&path, &without)?;
    let now = query_default()?;
    Ok(format!("{}: now {}, Flea's line removed from {}", MIME, handler_name(&now), path.display()))
}

// D-Bus keeps the FIRST registration for a name it reads, and it reads the data home before every
// system directory, so a file here outranks the packaged rivals without touching them.
fn claim_service() -> Result<String, String> {
    let path = service_path()?;
    // No packaged registration is nothing to put in front, the picker step's shape of precondition rather than a failure.
    let Some(packaged) = data_file(PACKAGED_SERVICE) else {
        return Ok(format!("{}: skipped, {} is not installed in any data folder", BUS_NAME, PACKAGED_SERVICE));
    };
    let want = service_text(&packaged_exec(&packaged)?);
    let line = match fs::read_to_string(&path) {
        Ok(held) if held == want => format!("{}: already Flea's, in {}", BUS_NAME, path.display()),
        Ok(held) if held.starts_with(MARK) => {
            replace_file(&path, &want)?;
            format!(
                "{}: Flea's, {} rewritten because the packaged registration changed",
                BUS_NAME,
                path.display()
            )
        }
        Ok(_) => {
            return Err(format!(
                "{} is already there and Flea did not write it, so it was left alone; remove it yourself to let Flea answer {}",
                path.display(),
                BUS_NAME
            ));
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let dir = service_dir()?;
            fs::create_dir_all(&dir).map_err(|e| {
                format!("{} could not be created: {}", dir.display(), io_message(&e))
            })?;
            create_file(&path, &want)?;
            format!(
                "{}: Flea, written to {}, which is read before every system folder",
                BUS_NAME,
                path.display()
            )
        }
        Err(e) => {
            return Err(format!(
                "{} could not be read: {}",
                path.display(),
                io_message(&e)
            ))
        }
    };
    Ok(bus::reload_note(line))
}

fn release_service() -> Result<String, String> {
    let path = service_path()?;
    let text = match fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(format!("{}: nothing to undo, {} does not exist", BUS_NAME, path.display()));
        }
        Err(e) => return Err(format!("{} could not be read: {}", path.display(), io_message(&e))),
    };
    if !text.starts_with(MARK) {
        return Ok(format!("{}: nothing to undo, Flea did not write {}", BUS_NAME, path.display()));
    }
    fs::remove_file(&path).map_err(|e| format!("{} could not be removed: {}", path.display(), io_message(&e)))?;
    // Only the two directories the claim itself may have created: remove_dir refuses a directory
    // that still holds anything, so another application's service file keeps both of them.
    let dir = service_dir()?;
    let pruned =
        fs::remove_dir(&dir).is_ok() && dir.parent().is_some_and(|up| fs::remove_dir(up).is_ok());
    let line = if pruned {
        format!(
            "{}: Flea's registration and the folders it created removed from {}",
            BUS_NAME,
            path.display()
        )
    } else {
        format!(
            "{}: Flea's registration removed from {}",
            BUS_NAME,
            path.display()
        )
    };
    Ok(bus::reload_note(line))
}

// Whatever the installed registration names, never a path written down here.
fn packaged_exec(packaged: &Path) -> Result<String, String> {
    let text = fs::read_to_string(packaged).map_err(|e| format!("{} could not be read: {}", packaged.display(), io_message(&e)))?;
    exec_line(&text)
        .map(str::to_string)
        .ok_or_else(|| format!("{} names no Exec, so there is nothing for {} to run", packaged.display(), BUS_NAME))
}

// The packaged registration, of which only the Exec is copied:
//   [D-BUS Service]
//   Name=org.freedesktop.FileManager1
//   Exec=/usr/lib/flea/flea-filemanager1
fn exec_line(text: &str) -> Option<&str> {
    text.lines()
        .find_map(|line| line.strip_prefix("Exec="))
        .map(str::trim)
        .filter(|exec| !exec.is_empty())
}

// dbus-broker 37 and dbus-daemon 1.16.2 both take a comment here, measured on this box, and today's
// bug was a user-level service file nobody could trace, so the first line says who wrote it.
fn service_text(exec: &str) -> String {
    format!("{}\n[D-BUS Service]\nName={}\nExec={}\n", MARK, BUS_NAME, exec)
}

fn service_dir() -> Result<PathBuf, String> {
    Ok(data_home()?.join("dbus-1").join("services"))
}

fn service_path() -> Result<PathBuf, String> {
    Ok(service_dir()?.join(format!("{}.service", BUS_NAME)))
}

fn handler_name(id: &str) -> &str {
    if id.is_empty() {
        "nothing"
    } else {
        id
    }
}

fn query_default() -> Result<String, Refusal> {
    xdg_mime(&["query", "default", MIME])
}

// xdg-mime keeps its own stderr, so its complaint reaches the user and nothing here restates it.
fn xdg_mime(args: &[&str]) -> Result<String, Refusal> {
    let mut command = if args.first() == Some(&"query") {
        crate::backend::locale::command("xdg-mime")
    } else {
        Command::new("xdg-mime")
    };
    let out = command
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|_| missing_xdg_mime())?;
    if !out.status.success() {
        return Err(exited(args, out.status.code()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn missing_xdg_mime() -> Refusal {
    Refusal { text: "xdg-mime is not installed. Install xdg-utils.".to_string(), status: EXIT_XDG_MIME }
}

// A signal leaves no status, which reads as -1.
fn exited(args: &[&str], code: Option<i32>) -> Refusal {
    Refusal { text: format!("xdg-mime {} could not finish (exit status {})", args.join(" "), code.unwrap_or(-1)), status: EXIT_XDG_MIME }
}

fn mimeapps_path() -> Result<PathBuf, String> {
    Ok(config_home()?.join("mimeapps.list"))
}

// Sample: hyprland-mimeapps.list has [Default Applications] with inode/directory=folio.desktop.
fn shadowing_mimeapps(config: &Path, desktops: &str, now: &str) -> Option<PathBuf> {
    if now.is_empty() || now == DESKTOP_ID {
        return None;
    }
    for desktop in desktops
        .split(':')
        .filter(|name| !name.is_empty() && !name.contains('/'))
    {
        let path = config.join(format!("{}-mimeapps.list", desktop.to_ascii_lowercase()));
        let Ok(text) = read_text(&path, MIMEAPPS_MAX) else {
            continue;
        };
        let mut in_defaults = false;
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with('[') {
                in_defaults = trimmed == "[Default Applications]";
            } else if in_defaults {
                let Some(value) = trimmed
                    .strip_prefix(MIME)
                    .and_then(|rest| rest.strip_prefix('='))
                else {
                    continue;
                };
                if value.split(';').any(|id| id.trim() == now) {
                    return Some(path);
                }
                break;
            }
        }
    }
    None
}

// Proof the package landed, the same search chooser::installed_portal() makes for its own file.
fn installed_entry() -> Option<PathBuf> {
    data_file(&format!("applications/{}", DESKTOP_ID))
}

// The per-user file xdg-mime writes, of which only the [Default Applications] section is ours to touch:
//   [Default Applications]
//   inode/directory=com.thisisgm.flea.desktop
//   image/png=imv.desktop
// Returns the file without Flea's claim on `mime`, or None when the file makes no such claim.
pub fn drop_default(text: &str, mime: &str, id: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut in_defaults = false;
    let mut changed = false;
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        let newline = &line[body.len()..];
        if body.starts_with('[') {
            in_defaults = body == "[Default Applications]";
        } else if in_defaults {
            if let Some(value) = body.strip_prefix(mime).and_then(|rest| rest.strip_prefix('=')) {
                // A value is a semicolon list: gio writes a trailing semicolon and xdg-mime writes none.
                let all: Vec<&str> = value.split(';').filter(|v| !v.is_empty()).collect();
                let kept: Vec<&str> = all.iter().copied().filter(|v| *v != id).collect();
                if kept.len() != all.len() {
                    changed = true;
                    if !kept.is_empty() {
                        out.push_str(mime);
                        out.push('=');
                        out.push_str(&kept.join(";"));
                        out.push_str(newline);
                    }
                    continue;
                }
            }
        }
        out.push_str(line);
    }
    if changed {
        Some(out)
    } else {
        None
    }
}

#[cfg(test)]
#[path = "defaults_tests.rs"]
mod tests;
