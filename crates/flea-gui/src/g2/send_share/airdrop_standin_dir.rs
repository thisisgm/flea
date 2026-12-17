//! The directory a stand-in omdrop lives in for one test.
use std::fs::{DirBuilder, File};
use std::io::ErrorKind;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

// A stand-in omdrop's own directory: fresh for every call, so nothing an earlier run left is read, and removed with it.
pub(super) struct StandInDir(PathBuf);

impl StandInDir {
    pub(super) fn fresh(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let pid = std::process::id();
        let root = loop {
            let n = NEXT.fetch_add(1, Ordering::SeqCst);
            let candidate = std::env::temp_dir().join(format!("flea-omdrop-{tag}-{pid}-{n}"));
            match DirBuilder::new().mode(0o700).create(&candidate) {
                Ok(()) => break candidate,
                Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
                Err(err) => panic!("create stand-in dir {}: {err}", candidate.display()),
            }
        };
        File::create_new(root.join(".flea-test-sandbox")).expect("create stand-in sandbox marker");
        Self(root)
    }
}

impl std::ops::Deref for StandInDir {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for StandInDir {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for StandInDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
