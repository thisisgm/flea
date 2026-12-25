//! Locate final Cargo artifacts without depending on an intermediate unit's hash.
use std::{
    fs::{self, File, OpenOptions},
    io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::SystemTime,
};

#[allow(dead_code)]
#[path = "cargo_artifacts_fresh.rs"]
mod freshness;

/// A verified backend binary pinned to a test-owned path, removed on drop.
#[allow(dead_code)]
pub(crate) struct PinnedBinary {
    path: PathBuf,
    dir: Option<PathBuf>,
}

#[allow(dead_code)]
impl PinnedBinary {
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Release drop cleanup when the caller manages the path lifetime (for example via `atexit`).
    pub(crate) fn into_path(mut self) -> PathBuf {
        self.dir = None;
        std::mem::take(&mut self.path)
    }
}

impl Drop for PinnedBinary {
    fn drop(&mut self) {
        if !self.path.as_os_str().is_empty() {
            let _ = fs::remove_file(&self.path);
        }
        if let Some(dir) = self.dir.take() {
            let _ = fs::remove_dir(dir);
        }
    }
}

#[allow(dead_code)]
pub(crate) struct PinRecord {
    pub(crate) dev: u64,
    pub(crate) ino: u64,
    pub(crate) modified: SystemTime,
}

// Sample input: <target>/<profile>/deps/flea_gui-1a2b (Cargo 1.99) or <target>/<profile>/build/flea-gui/1a2b/out/flea_gui-1a2b (Cargo 1.100), both give <target>/<profile>.
pub(crate) fn profile_dir(executable: &Path) -> PathBuf {
    for directory in executable.ancestors().skip(1) {
        if matches!(
            directory.file_name().and_then(|name| name.to_str()),
            Some("deps" | "examples")
        ) {
            return directory
                .parent()
                .expect("Cargo profile directory")
                .to_path_buf();
        }
        if directory.file_name().is_some_and(|name| name == "out")
            && let Some(build) = directory.ancestors().nth(3)
            && build.file_name().is_some_and(|name| name == "build")
        {
            return build
                .parent()
                .expect("Cargo profile directory")
                .to_path_buf();
        }
    }
    panic!(
        "cannot locate Cargo's final artifact directory from {}",
        executable.display()
    );
}

#[allow(dead_code)]
pub(crate) fn binary(name: &str) -> PathBuf {
    let declared = if name == "flea" {
        option_env!("CARGO_BIN_EXE_flea")
    } else {
        None
    };
    declared.map(PathBuf::from).unwrap_or_else(|| {
        profile_dir(&std::env::current_exe().expect("the test executable has a path")).join(name)
    })
}

/// Pin a built Cargo binary to a private path and return the pinned inode identity and mtime.
#[allow(dead_code)]
pub(crate) fn pin_binary_with_meta(built: &Path, destination: &Path) -> Option<PinRecord> {
    let _ = fs::remove_file(destination);
    if fs::hard_link(built, destination).is_ok() {
        let meta = fs::metadata(destination).ok()?;
        return Some(PinRecord {
            dev: meta.dev(),
            ino: meta.ino(),
            modified: meta.modified().ok()?,
        });
    }
    copy_pinned_with_meta(built, destination)
}

/// Cross-device fallback: open the source once, read identity from that fd, and copy its bytes.
#[allow(dead_code)]
pub(crate) fn copy_pinned_with_meta(built: &Path, destination: &Path) -> Option<PinRecord> {
    let mut src = File::open(built).ok()?;
    let meta = src.metadata().ok()?;
    let record = PinRecord {
        dev: meta.dev(),
        ino: meta.ino(),
        modified: meta.modified().ok()?,
    };
    let staging = destination.with_extension(format!("tmp-{}", std::process::id()));
    let _ = fs::remove_file(&staging);
    let copied = (|| -> io::Result<()> {
        let mut dst = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&staging)?;
        io::copy(&mut src, &mut dst)?;
        dst.set_permissions(meta.permissions())?;
        Ok(())
    })();
    if copied.is_ok() && fs::rename(&staging, destination).is_ok() {
        return Some(record);
    }
    let _ = fs::remove_file(&staging);
    None
}

/// Pin a built Cargo binary to a process-private path so a concurrent rebuild cannot unlink it.
#[allow(dead_code)]
pub(crate) fn pin_binary(built: &Path, destination: &Path) -> Option<PathBuf> {
    pin_binary_with_meta(built, destination).map(|_| destination.to_path_buf())
}

/// Pin Cargo's built binary first, then verify the pinned inode matches this workspace with no
/// extra features and no drifted source, build-script input, or compile-time env dep.
#[allow(dead_code)]
pub(crate) fn pin_fresh_binary(
    workspace: &Path,
    name: &str,
    library: &Path,
    destination: &Path,
) -> Option<PinnedBinary> {
    let path = freshness::pin_fresh_binary_with_hook(
        workspace,
        &binary(name),
        name,
        library,
        destination,
        |key| std::env::var(key).ok(),
        || {},
    )?;
    Some(PinnedBinary { path, dir: None })
}

/// Pin Cargo's built binary inside an owned directory that is removed together with the pin on drop.
#[allow(dead_code)]
pub(crate) fn pin_fresh_binary_in(
    workspace: &Path,
    name: &str,
    library: &Path,
    dir: &Path,
    file_name: &str,
) -> Option<PinnedBinary> {
    fs::create_dir_all(dir).ok()?;
    let destination = dir.join(file_name);
    match freshness::pin_fresh_binary_with_hook(
        workspace,
        &binary(name),
        name,
        library,
        &destination,
        |key| std::env::var(key).ok(),
        || {},
    ) {
        Some(path) => Some(PinnedBinary {
            path,
            dir: Some(dir.to_path_buf()),
        }),
        None => {
            let _ = fs::remove_dir(dir);
            None
        }
    }
}

#[cfg(test)]
#[path = "cargo_artifacts_tests.rs"]
mod tests;
