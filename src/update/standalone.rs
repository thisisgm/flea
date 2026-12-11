use super::{
    archive, transport,
    version::Version,
    workdir::{make_tree, owned_dir, trusted_ancestry, WorkDir},
};
use std::fs;
use std::io;
use std::os::unix::fs::{symlink, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

const META: &str = ".flea-install-meta";
const ARCH: &str = std::env::consts::ARCH;

#[derive(Debug)]
pub(super) struct Install {
    root: PathBuf,
    running: PathBuf,
}

impl Install {
    pub fn detect(exe: &Path) -> Option<Self> {
        let dir = exe.parent()?;
        let running = if dir.file_name()?.to_str()? == "bin" {
            dir.parent()?
        } else {
            dir
        };
        Version::release(running.file_name()?.to_str()?)?;
        let versions = running.parent()?;
        if versions.file_name()?.to_str()? != "versions" {
            return None;
        }
        let root = versions.parent()?;
        if let Some(configured) = crate::userfile::env_dir("FLEA_HOME") {
            if configured.canonicalize().ok()?.as_path() != root {
                return None;
            }
        }
        trusted_ancestry(root).ok()?;
        for path in [root, versions, running] {
            owned_dir(path, 0o022).ok()?;
        }
        transport::open_regular(&running.join(META)).ok()?;
        let install = Self {
            root: root.to_path_buf(),
            running: running.to_path_buf(),
        };
        install.current().ok()?;
        Some(install)
    }

    fn current(&self) -> io::Result<PathBuf> {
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
        owned_dir(&target, 0o022)?;
        transport::open_regular(&target.join(META))?;
        Ok(target)
    }

    pub fn apply(&self, asset: fs::File, version: &str, digest: &str) -> io::Result<()> {
        if Version::release(version).is_none() {
            return Err(io::Error::other("invalid standalone update version"));
        }
        // The standalone installer takes the same flock on the installation directory.
        let lock = fs::OpenOptions::new()
            .read(true)
            .custom_flags(crate::oflags::O_DIRECTORY | crate::oflags::O_NOFOLLOW)
            .open(&self.root)?;
        if !crate::uistore::try_lock_exclusive(&lock)? {
            return Err(io::Error::other(
                "another standalone install is in progress",
            ));
        }
        owned_dir(&self.root.join("versions"), 0o022)?;
        let previous = self.current()?;
        if previous != self.running {
            return Err(io::Error::other(
                "Flea changed on disk, restart it before updating",
            ));
        }
        let name = format!("flea-{version}-linux-{ARCH}");
        let stage = WorkDir::new(&self.root)?;
        let target = self.root.join("versions").join(version);
        let staged = stage.path().join("version");
        let marker = format!("sha256={digest}\n");
        match target.symlink_metadata() {
            Ok(_) => {
                owned_dir(&target, 0o022)?;
                let mut saved = String::new();
                use std::io::Read;
                transport::open_regular(&target.join(META))?
                    .take(128)
                    .read_to_string(&mut saved)?;
                if saved != marker {
                    return Err(io::Error::other(
                        "that version directory already holds different files",
                    ));
                }
                smoke(&target, version)?;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                archive::unpack(asset, stage.path(), &name)?;
                arrange(&stage.path().join(name), &staged)?;
                fs::write(staged.join(META), marker)?;
                smoke(&staged, version)?;
                fs::rename(&staged, &target)?;
            }
            Err(error) => return Err(error),
        }
        let link = stage.path().join("current");
        symlink(Path::new("versions").join(version), &link)?;
        fs::rename(&link, self.root.join("current"))
    }

    pub fn relaunch(&self) -> io::Result<Child> {
        let current = self.current()?;
        let mut command = Command::new(program(&current)?);
        crate::terminal::detach(&mut command);
        flea::runharden::harden(&mut command);
        command.spawn()
    }
}

fn arrange(source: &Path, target: &Path) -> io::Result<()> {
    let bin = target.join("bin");
    let share = target.join("share/flea");
    let lib = target.join("lib");
    for dir in [&bin, &share, &lib] {
        make_tree(dir, 0o755)?;
    }
    for name in ["flea", "flea-gui"] {
        transport::open_regular(&source.join(name))?;
        fs::rename(source.join(name), bin.join(name))?;
    }
    owned_dir(&source.join("tools"), 0o022)?;
    fs::rename(source.join("tools"), lib.join("flea"))?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        fs::rename(entry.path(), share.join(entry.file_name()))?;
    }
    Ok(())
}

fn program(version: &Path) -> io::Result<PathBuf> {
    let bin = version.join("bin");
    owned_dir(&bin, 0o022)?;
    let path = bin.join("flea");
    transport::open_regular(&path)?;
    Ok(path)
}

fn smoke(root: &Path, version: &str) -> io::Result<()> {
    let mut child = Command::new("timeout");
    child
        .args(["--kill-after=2s", "10s"])
        .arg(program(root)?)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    flea::runharden::harden(&mut child);
    let mut child = child.spawn()?;
    use std::io::Read;
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("could not read staged version output"))?
        .take(256)
        .read_to_end(&mut bytes);
    if read.is_err() || bytes.len() == 256 {
        let _ = child.kill();
    }
    if !child.wait()?.success() || read.is_err() || bytes != format!("{version}\n").as_bytes() {
        return Err(io::Error::other(
            "the staged Flea did not report the expected version",
        ));
    }
    Ok(())
}

#[cfg(test)]
#[path = "standalone_tests.rs"]
mod tests;
