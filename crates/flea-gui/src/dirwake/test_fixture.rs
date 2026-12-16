use std::fs::{self, DirBuilder};
use std::io::ErrorKind;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

pub(crate) struct Scratch(PathBuf);

const MARKER: &str = ".flea-test-sandbox";

impl Scratch {
    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let path = self.path();
        assert!(path.is_absolute() && !path.as_os_str().is_empty());
        assert_eq!(path.parent(), Some(Path::new("/tmp")));
        assert_eq!(path.canonicalize().unwrap(), path);
        assert!(fs::symlink_metadata(path.join(MARKER)).unwrap().is_file());
        fs::remove_dir_all(path).unwrap();
    }
}

pub(crate) fn scratch(name: &str) -> Scratch {
    assert!(!name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let path = loop {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            Path::new("/tmp").join(format!("flea-dirwake-{name}-{}-{id}", std::process::id()));
        match DirBuilder::new().mode(0o700).create(&path) {
            Ok(()) => break path,
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => panic!("create directory wake fixture {}: {error}", path.display()),
        }
    };
    if let Err(error) = fs::write(path.join(MARKER), "directory wake fixture\n") {
        let _ = fs::remove_file(path.join(MARKER));
        let _ = fs::remove_dir(&path);
        panic!("mark directory wake fixture {}: {error}", path.display());
    }
    Scratch(path)
}
