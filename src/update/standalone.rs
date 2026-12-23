use super::archive;
use flea::update_local::{
    executable, launcher, open_regular, owned_install_dir,
    version::Version,
    workdir::{make_tree, WorkDir},
    Layout, META,
};
use std::fs;
use std::io::{self, Read};
use std::os::unix::fs::{symlink, OpenOptionsExt};
use std::path::Path;
use std::process::{Child, Command, Stdio};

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
pub(super) struct Install(Layout);

impl Install {
    pub fn detect(exe: &Path) -> Option<Self> {
        Layout::detect(exe).map(Self)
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
        let root = self.0.root();
        let _lock = InstallLock::take(root)?;
        owned_install_dir(&root.join("versions"))?;
        let previous = self.0.current()?;
        if previous != self.0.running() {
            return Err(io::Error::other(
                "Flea changed on disk, restart it before updating",
            ));
        }
        WorkDir::sweep_stages(root)?;
        let name = format!("flea-{version}-linux-{ARCH}");
        let stage = WorkDir::new(root)?;
        let target = root.join("versions").join(version);
        let staged = stage.path().join("version");
        let marker = format!("sha256={digest}\n");
        let candidate = match target.symlink_metadata() {
            Ok(_) => {
                owned_install_dir(&target)?;
                let mut saved = String::new();
                open_regular(&target.join(META))?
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
        fs::rename(&link, root.join("current"))
    }

    pub fn relaunch(&self) -> io::Result<Child> {
        let current = self.0.current()?;
        let mut command = Command::new(launcher(&current)?);
        crate::terminal::detach(&mut command);
        flea::runharden::harden(&mut command);
        command.spawn()
    }
}

struct InstallLock(fs::File);

impl InstallLock {
    fn take(root: &Path) -> io::Result<Self> {
        // The standalone installer takes the same flock on the installation directory.
        let file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(crate::oflags::O_DIRECTORY | crate::oflags::O_NOFOLLOW)
            .open(root)?;
        if !crate::uistore::try_lock_exclusive(&file)? {
            return Err(io::Error::other(
                "another standalone install is in progress",
            ));
        }
        Ok(Self(file))
    }
}

impl Drop for InstallLock {
    fn drop(&mut self) {
        // A sibling fork can retain the open file description until exec even with CLOEXEC.
        let _ = crate::uistore::unlock(&self.0);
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
    let airdrop = source.join("flea-airdrop");
    if airdrop.is_file() {
        fs::rename(airdrop, bin.join("flea-airdrop"))?;
    }
    fs::rename(source.join("tools"), lib.join("flea"))?;
    let airdropd = source.join("flea-airdropd");
    if airdropd.is_file() {
        fs::rename(airdropd, lib.join("flea/flea-airdropd"))?;
    }
    let bundled = source.join("examples/plugins");
    if bundled.is_dir() {
        fs::rename(bundled, share.join("plugins"))?;
        let _ = fs::remove_dir(source.join("examples"));
    }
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
        owned_install_dir(&dir).map_err(|err| {
            io::Error::other(format!(
                "invalid standalone directory {}: {err}",
                dir.display()
            ))
        })?;
    }
    for file in ASSET_FILES {
        let path = share.join(file);
        open_regular(&path).map_err(|err| {
            io::Error::other(format!(
                "invalid standalone asset {}: {err}",
                path.display()
            ))
        })?;
    }
    for program in [
        version.join("bin/flea"),
        version.join("bin/flea-gui"),
        version.join("bin/flea-airdrop"),
        helpers.join("flea-airdropd"),
    ]
    .into_iter()
    .chain(HELPERS.map(|name| helpers.join(name)))
    {
        executable(&program)?;
    }
    Ok(())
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

#[cfg(test)]
#[path = "standalone_plugin_tests.rs"]
mod plugin_tests;
