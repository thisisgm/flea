use super::{
    archive, transport,
    version::Version,
    workdir::{make_tree, owned_dir, trusted_ancestry, WorkDir},
};
use std::fs;
use std::io::{self, Read};
use std::os::unix::fs::{symlink, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

const META: &str = ".flea-install-meta";
const ARCH: &str = std::env::consts::ARCH;
const META_LIMIT: u64 = 128;
const SMOKE_OUTPUT_LIMIT: u64 = 256;
const SMOKE_TIMEOUT: &str = "10s";
const SMOKE_KILL_AFTER: &str = "--kill-after=2s";
const HELPERS: [&str; 5] = [
    "flea-gio-auth",
    "flea-udisks",
    "flea-portal",
    "flea-filemanager1",
    "flea-mpris",
];
const ASSET_DIRS: [&str; 4] = ["ui", "i18n", "shelf", "packaging"];
const ASSET_FILES: [&str; 5] = [
    "LICENSE",
    "THIRD-PARTY-LICENSES.txt",
    "ui/qmldir",
    "ui/boot/shell.qml",
    "shelf/manifest.json",
];

#[derive(Debug)]
pub(super) struct Install {
    root: PathBuf,
    running: PathBuf,
}

impl Install {
    pub fn detect(exe: &Path) -> Option<Self> {
        let running = exe.parent()?.parent()?;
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
        if launcher(running).ok()?.as_path() != exe {
            return None;
        }
        transport::open_regular(&running.join(META)).ok()?;
        let install = Self {
            root: root.to_path_buf(),
            running: running.to_path_buf(),
        };
        launcher(&install.current().ok()?).ok()?;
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

    pub fn apply(
        &self,
        asset: fs::File,
        version: &str,
        digest: &str,
        recheck_channel: impl FnOnce() -> Result<(), String>,
    ) -> io::Result<()> {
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
        let candidate = match target.symlink_metadata() {
            Ok(_) => {
                owned_dir(&target, 0o022)?;
                let mut saved = String::new();
                transport::open_regular(&target.join(META))?
                    .take(META_LIMIT)
                    .read_to_string(&mut saved)?;
                if saved != marker {
                    return Err(io::Error::other(
                        "that version directory already holds different files",
                    ));
                }
                &target
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                archive::unpack(asset, stage.path(), &name)?;
                arrange(&stage.path().join(name), &staged)?;
                fs::write(staged.join(META), marker)?;
                &staged
            }
            Err(error) => return Err(error),
        };
        validate(candidate)?;
        smoke(candidate, version)?;
        let link = stage.path().join("current");
        symlink(Path::new("versions").join(version), &link)?;
        recheck_channel().map_err(io::Error::other)?;
        if candidate == &staged {
            fs::rename(&staged, &target)?;
        }
        fs::rename(&link, self.root.join("current"))
    }

    pub fn relaunch(&self) -> io::Result<Child> {
        let current = self.current()?;
        let mut command = Command::new(launcher(&current)?);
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
        fs::rename(source.join(name), bin.join(name))?;
    }
    fs::rename(source.join("tools"), lib.join("flea"))?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        fs::rename(entry.path(), share.join(entry.file_name()))?;
    }
    Ok(())
}

fn validate(version: &Path) -> io::Result<()> {
    let share = version.join("share/flea");
    let helpers = version.join("lib/flea");
    for dir in [
        version.join("bin"),
        version.join("lib"),
        helpers.clone(),
        version.join("share"),
        share.clone(),
        share.join("ui/boot"),
    ]
    .into_iter()
    .chain(ASSET_DIRS.map(|dir| share.join(dir)))
    {
        owned_dir(&dir, 0o022).map_err(|err| {
            io::Error::other(format!(
                "invalid standalone directory {}: {err}",
                dir.display()
            ))
        })?;
    }
    for file in ASSET_FILES {
        let path = share.join(file);
        transport::open_regular(&path).map_err(|err| {
            io::Error::other(format!(
                "invalid standalone asset {}: {err}",
                path.display()
            ))
        })?;
    }
    for program in [version.join("bin/flea"), version.join("bin/flea-gui")]
        .into_iter()
        .chain(HELPERS.map(|name| helpers.join(name)))
    {
        executable(&program)?;
    }
    Ok(())
}

fn executable(path: &Path) -> io::Result<()> {
    let result = transport::open_regular(path).and_then(|file| file.metadata());
    match result {
        Ok(meta) if meta.len() == 0 => {
            Err(io::Error::other(format!("{} is empty", path.display())))
        }
        Ok(meta) if meta.permissions().mode() & 0o100 != 0 => Ok(()),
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

fn launcher(version: &Path) -> io::Result<PathBuf> {
    let bin = version.join("bin");
    owned_dir(&bin, 0o022)?;
    let path = bin.join("flea");
    executable(&path)?;
    Ok(path)
}

fn smoke(root: &Path, version: &str) -> io::Result<()> {
    smoke_with_timeout(root, version, SMOKE_TIMEOUT)
}

fn smoke_with_timeout(root: &Path, version: &str, deadline: &str) -> io::Result<()> {
    let mut child = Command::new("timeout");
    child
        .args([SMOKE_KILL_AFTER, deadline])
        .arg(launcher(root)?)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    flea::runharden::harden(&mut child);
    let mut child = child.spawn()?;
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("could not read staged version output"))?
        .take(SMOKE_OUTPUT_LIMIT + 1)
        .read_to_end(&mut bytes);
    // Keep timeout alive after closing the pipe so it can terminate and reap the staged launcher.
    if !child.wait()?.success()
        || read.is_err()
        || bytes.len() as u64 > SMOKE_OUTPUT_LIMIT
        || bytes != format!("{version}\n").as_bytes()
    {
        return Err(io::Error::other(
            "the staged Flea did not report the expected version",
        ));
    }
    Ok(())
}

#[cfg(test)]
#[path = "standalone_tests.rs"]
mod tests;
