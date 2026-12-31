// flea --default: the per-user steps pacman cannot own, see docs/install.md "Make Flea the default".
use crate::error::io_message;
use crate::hyprkeys;
use crate::userfile::{create_file, data_file, data_home, replace_file};
use flea::udiskierule;
use std::fs;
use std::path::{Path, PathBuf};

#[path = "defaults_bus.rs"]
mod bus;
#[path = "defaults/mime.rs"]
mod mime;
#[path = "defaults/rollback.rs"]
mod rollback;
#[path = "defaults/shadow.rs"]
mod shadow;
#[path = "defaults/stage.rs"]
mod stage;
#[path = "omarchydock.rs"]
mod omarchydock;
#[path = "omarchyicons.rs"]
pub(crate) mod omarchyicons;

const MIMEAPPS_MAX: u64 = 1024 * 1024;

// The entry packaging/ installs; the desktop resolves the id to that file, so a missing file is a claim on nothing.
pub const DESKTOP_ID: &str = "com.thisisgm.flea.desktop";
// Directories and trash:// only: a file manager that takes image or archive types is a bad citizen.
const MIME: &str = "inode/directory";
#[cfg(test)]
use drop::{drop_default, prepend_default, user_handlers};
#[cfg(test)]
use mime::{exited, missing_xdg_mime, TRASH_MIME};
#[cfg(test)]
use shadow::{desktop_mimeapps_for, shadowing_mimeapps, shadowing_mimeapps_for};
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

// flea --default --no-udiskie
pub fn claim_without_udiskie() -> i32 {
    claim_with(installed_entry(), false)
}

// Split from claim() so a test can answer for a build that has no desktop entry.
fn claim_from(entry: Option<PathBuf>) -> i32 {
    claim_with(entry, true)
}

fn claim_with(entry: Option<PathBuf>, udiskie: bool) -> i32 {
    if entry.is_none() {
        eprintln!(
            "flea: {} is not installed in any applications folder, so nothing was made the default. Install the package first.",
            DESKTOP_ID
        );
        return EXIT_UNINSTALLED;
    }
    let mimes = mime::claim_mimes();
    let mut rest = vec![claim_service(), hyprkeys::claim()];
    if udiskie {
        rest.push(udiskierule::claim());
    }
    rest.extend([omarchydock::claim(), omarchyicons::claim()]);
    report_all(mimes.into_iter().chain(rest.into_iter().map(|r| r.map_err(Refusal::from))))
}

// flea --default off
pub fn release() -> i32 {
    release_with(true)
}

// flea --default off --no-udiskie
pub fn release_without_udiskie() -> i32 {
    release_with(false)
}

fn release_with(udiskie: bool) -> i32 {
    let mimes = mime::release_mimes();
    let mut rest = vec![release_service(), hyprkeys::release()];
    if udiskie {
        rest.push(udiskierule::release());
    }
    rest.extend([omarchydock::release(), omarchyicons::release()]);
    report_all(mimes.into_iter().chain(rest.into_iter().map(|r| r.map_err(Refusal::from))))
}

// Each half stands on its own, so a failure in one still leaves the others' lines on screen.
#[cfg(test)]
fn report(
    mime: Result<String, Refusal>,
    rest: impl IntoIterator<Item = Result<String, String>>,
) -> i32 {
    report_all(std::iter::once(mime).chain(rest.into_iter().map(|r| r.map_err(Refusal::from))))
}

fn report_all(halves: impl IntoIterator<Item = Result<String, Refusal>>) -> i32 {
    let mut status = 0;
    for half in halves {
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

// Proof the package landed, the same search chooser::installed_portal() makes for its own file.
fn installed_entry() -> Option<PathBuf> {
    data_file(&format!("applications/{}", DESKTOP_ID))
}

#[path = "defaults/drop.rs"]
mod drop;

#[cfg(test)]
#[path = "defaults_tests.rs"]
mod tests;
