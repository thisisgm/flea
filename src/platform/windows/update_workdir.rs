//! Windows update workdir helpers matching `update::workdir`.
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub fn owned_dir(path: &Path, _forbidden_mode: u32) -> io::Result<()> {
    if !path.is_dir() {
        return Err(io::Error::other("not a directory"));
    }
    Ok(())
}

pub(super) fn trusted_ancestry(_path: &Path) -> io::Result<()> {
    Ok(())
}

pub fn make_tree(path: &Path, _mode: u32) -> io::Result<()> {
    fs::create_dir_all(path)
}

pub fn cache() -> io::Result<PathBuf> {
    let base = crate::userfile::cache_home().join("flea-updates");
    fs::create_dir_all(&base)?;
    Ok(base)
}

pub struct WorkDir {
    path: PathBuf,
    keep: bool,
}

impl WorkDir {
    pub fn download(parent: &Path) -> io::Result<Self> {
        Self::new(parent)
    }
    pub fn sweep_stages(_parent: &Path) -> io::Result<()> {
        Ok(())
    }
    pub fn new(parent: &Path) -> io::Result<Self> {
        let path = parent.join(format!("flea-work-{}", std::process::id()));
        fs::create_dir_all(&path)?;
        Ok(Self { path, keep: false })
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn marker(&self) -> PathBuf {
        self.path.join(".flea-update-work")
    }
    pub fn hand_off(&mut self, launch: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        self.keep = true;
        launch()
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        if !self.keep {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}
