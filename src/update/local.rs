//! The managed installation layout shared by the CLI and the About probe.
#[path = "version.rs"]
pub mod version;
#[cfg(unix)]
#[path = "workdir.rs"]
pub mod workdir;
#[cfg(not(unix))]
#[path = "../platform/windows/update_workdir.rs"]
pub mod workdir;

use crate::oflags::{O_NOFOLLOW, O_NONBLOCK};
use std::fs::{self, File, OpenOptions};
use std::io;
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use version::Version;
use workdir::{owned_dir, trusted_ancestry};

pub const META: &str = ".flea-install-meta";
pub(crate) const SHARED_WRITE: u32 = 0o022;
const OWNER_EXECUTE: u32 = 0o100;

#[derive(Debug)]
pub struct Layout {
    root: PathBuf,
    running: PathBuf,
}

impl Layout {
    pub fn detect(exe: &Path) -> Option<Self> {
        let running = exe.parent()?.parent()?;
        Version::release(running.file_name()?.to_str()?)?;
        let versions = running.parent()?;
        if versions.file_name()?.to_str()? != "versions" {
            return None;
        }
        let root = versions.parent()?;
        if let Some(configured) = crate::userfile::env_dir("FLEA_HOME")
            && configured.canonicalize().ok()?.as_path() != root {
                return None;
            }
        trusted_ancestry(root).ok()?;
        for path in [root, versions, running] {
            owned_install_dir(path).ok()?;
        }
        if launcher(running).ok()?.as_path() != exe {
            return None;
        }
        open_regular(&running.join(META)).ok()?;
        let layout = Self {
            root: root.to_path_buf(),
            running: running.to_path_buf(),
        };
        launcher(&layout.current().ok()?).ok()?;
        Some(layout)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn running(&self) -> &Path {
        &self.running
    }

    pub fn current(&self) -> io::Result<PathBuf> {
        let link = fs::read_link(self.root.join("current"))?;
        let target = self.root.join(link);
        let versions = self.root.join("versions");
        if target.parent() != Some(&versions)
            || target
                .file_name()
                .and_then(|text| text.to_str())
                .and_then(Version::release)
                .is_none()
        {
            return Err(io::Error::other(
                "current does not name a managed Flea version",
            ));
        }
        owned_install_dir(&target)?;
        open_regular(&target.join(META))?;
        Ok(target)
    }
}

pub fn owned_install_dir(path: &Path) -> io::Result<()> {
    owned_dir(path, SHARED_WRITE)
}

pub fn open_regular(path: &Path) -> io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    opts.custom_flags(O_NONBLOCK | O_NOFOLLOW);
    let file = opts.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("expected a regular update file"));
    }
    Ok(file)
}

pub fn executable(path: &Path) -> io::Result<()> {
    let result = open_regular(path).and_then(|file| file.metadata());
    match result {
        Ok(meta) if meta.len() == 0 => {
            Err(io::Error::other(format!("{} is empty", path.display())))
        }
        #[cfg(unix)]
        Ok(meta) if meta.permissions().mode() & OWNER_EXECUTE != 0 => Ok(()),
        #[cfg(not(unix))]
        Ok(_) => Ok(()),
        #[cfg(unix)]
        Ok(_) => Err(io::Error::other(format!(
            "{} is not executable",
            path.display()
        ))),
        Err(err) => Err(io::Error::other(format!(
            "could not open {}: {err}",
            path.display()
        ))),
    }
}

pub fn launcher(version: &Path) -> io::Result<PathBuf> {
    let bin = version.join("bin");
    owned_install_dir(&bin)?;
    let path = bin.join("flea");
    executable(&path)?;
    Ok(path)
}
