use crate::state::Shell;
use flea::ui_logic_settings_pages::{about, update};
#[cfg(not(windows))]
use flea::update_local::Layout;
use gpui::Context;
#[cfg(unix)]
use std::ffi::{c_char, c_int, CString};
#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
#[cfg(not(windows))]
use std::path::{Path, PathBuf};
#[cfg(not(windows))]
use std::process::Command;

#[cfg(test)]
#[path = "provenance_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "package_tests.rs"]
mod package_tests;

// Sample input: /usr/bin/flea, which pacman reports as owned by flea.
#[cfg(not(windows))]
fn owner(binary: &Path) -> String {
    Command::new("pacman")
        .arg("-Qqo")
        .arg(binary)
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .unwrap_or_default()
}

#[cfg(not(windows))]
const DEFAULT_PATH: &str = "/bin:/usr/bin";
#[cfg(unix)]
const AT_FDCWD: c_int = -100;
#[cfg(unix)]
const X_OK: c_int = 1;
#[cfg(unix)]
const AT_EACCESS: c_int = 0x200;

#[cfg(unix)]
unsafe extern "C" {
    fn faccessat(dir: c_int, path: *const c_char, mode: c_int, flags: c_int) -> c_int;
}

#[cfg(not(windows))]
fn can_execute(path: &Path) -> bool {
    #[cfg(unix)]
    {
        let Ok(name) = CString::new(path.as_os_str().as_bytes()) else {
            return false;
        };
        // SAFETY: name is a live NUL-terminated path and faccessat only reads it.
        path.is_file() && unsafe { faccessat(AT_FDCWD, name.as_ptr(), X_OK, AT_EACCESS) == 0 }
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

// Sample input: "flea" resolves through PATH and "./flea" uses the current directory.
#[cfg(not(windows))]
fn resolve(binary: PathBuf) -> Option<PathBuf> {
    let bytes = flea::bytename::os_bytes(binary.as_os_str());
    let path = if bytes.contains(&b'/') || bytes.contains(&b'\\') {
        binary
    } else {
        let search = std::env::var_os("PATH").unwrap_or_else(|| DEFAULT_PATH.into());
        std::env::split_paths(&search)
            .map(|dir| dir.join(&binary))
            .find(|path| can_execute(path))?
    };
    path.canonicalize().ok()
}

// Both pacman queries and the standalone layout check run on the background executor.
pub(super) fn probe() -> (String, about::PackageFacts, bool) {
    #[cfg(windows)]
    {
        let version = env!("CARGO_PKG_VERSION");
        let date = option_env!("FLEA_BUILD_DATE").unwrap_or("2026");
        let commit = option_env!("FLEA_BUILD_COMMIT").unwrap_or("win");
        let package = about::PackageFacts {
            package: format!("flea-windows-x86_64 {version}"),
            built: format!("{date} ({commit})"),
            signed: false,
        };
        return ("flea-windows".to_owned(), package, true);
    }
    #[cfg(not(windows))]
    {
        let Some(binary) = resolve(crate::window::startup::binary()) else {
            return (String::new(), about::PackageFacts::default(), false);
        };
        let owner = owner(&binary);
        let standalone = owner.is_empty() && Layout::detect(&binary).is_some();
        let package = if owner.is_empty() {
            about::PackageFacts::default()
        } else {
            Command::new("pacman")
                .args(["-Qi", &owner])
                .env("LC_ALL", "C")
                .output()
                .ok()
                .filter(|out| out.status.success())
                .map(|out| about::package_facts(&String::from_utf8_lossy(&out.stdout)))
                .unwrap_or_default()
        };
        (owner, package, standalone)
    }
}

// Failed package queries leave package and build facts unknown, as v0.3.12 AboutFacts does.
pub(super) fn apply(about: &mut about::Facts, owner: &str, package: &about::PackageFacts) {
    #[cfg(windows)]
    {
        about.source = flea::ui_logic_settings_pages::Text::data("GitHub Release (obuntu-os/flea)");
        if !package.package.is_empty() {
            about.package = Some(package.package.clone());
        } else if !owner.is_empty() {
            about.package = Some(owner.to_owned());
        }
        if !package.built.is_empty() {
            about.built.clone_from(&package.built);
        }
        return;
    }
    #[cfg(not(windows))]
    {
        about.source = about::installed_from(owner, package.signed);
        if owner.is_empty() {
            about.package = Some(String::new());
            return;
        }
        if !package.package.is_empty() {
            about.package = Some(package.package.clone());
        }
        if !package.built.is_empty() {
            about.built.clone_from(&package.built);
        }
    }
}

impl Shell {
    /// Apply the About probe while preserving package and standalone update answers.
    pub(super) fn settings_owner(
        &mut self,
        owner: &str,
        package: &about::PackageFacts,
        standalone: bool,
        cx: &mut Context<Self>,
    ) {
        if owner.is_empty() && !standalone && self.settings.update.kind != "standalone" {
            self.settings.update = update::Status {
                state: update::State::Unchecked,
                kind: "unowned".to_owned(),
                ..Default::default()
            };
            self.sync_settings_update(cx);
        }
        if let Some(view) = &self.settings.panel {
            view.update(cx, |view, cx| {
                apply(&mut view.panel.facts.about, owner, package);
                view.panel.rebuild();
                cx.notify();
            });
        }
    }
}
