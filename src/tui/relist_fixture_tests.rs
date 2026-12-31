use std::{
    fs::{self, OpenOptions},
    io::{self, Write as _},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

const FIXTURE_MARKER: &str = ".flea-loop4-fixture";
static FIXTURE_SEQ: AtomicU64 = AtomicU64::new(0);

pub(super) struct OwnedFixture {
    parent: PathBuf,
    root: PathBuf,
}

impl OwnedFixture {
    pub(super) fn new(tag: &str) -> Self {
        let parent = std::env::temp_dir();
        for _ in 0..64 {
            let seq = FIXTURE_SEQ.fetch_add(1, Ordering::Relaxed);
            let root = parent.join(format!("flea-loop4-{tag}-{}-{seq}", std::process::id()));
            match Self::create_at(root) {
                Ok(fixture) => return fixture,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("failed to create owned test fixture: {error}"),
            }
        }
        panic!("exhausted unique fixture names");
    }

    pub(super) fn create_at(root: PathBuf) -> io::Result<Self> {
        let parent = root
            .parent()
            .filter(|p| root.is_absolute() && !p.as_os_str().is_empty())
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "fixture root must be absolute")
            })?
            .to_path_buf();
        fs::create_dir(&root)?;
        let marker = root.join(FIXTURE_MARKER);
        let mut file = OpenOptions::new().write(true).create_new(true).open(&marker)?;
        file.write_all(b"owned loop4 test fixture\n")?;
        Ok(Self { parent, root })
    }

    pub(super) fn root(&self) -> &Path {
        &self.root
    }

    pub(super) fn write_file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        assert!(
            !name.is_empty() && !name.contains(['/', '\\', '\0']) && name != "." && name != "..",
            "fixture child name must be a single path component: {name:?}"
        );
        let path = self.root.join(name);
        assert!(path.is_absolute() && path.parent() == Some(self.root.as_path()));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .unwrap();
        file.write_all(bytes).unwrap();
        path
    }
}

fn remove_owned_tree(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.parent() != Some(dir) {
            continue;
        }
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            remove_owned_tree(&path);
        } else {
            let _ = fs::remove_file(&path);
        }
    }
    let _ = fs::remove_dir(dir);
}

impl Drop for OwnedFixture {
    fn drop(&mut self) {
        if self.root.is_absolute()
            && self.root.parent() == Some(self.parent.as_path())
            && self.root.join(FIXTURE_MARKER).is_file()
        {
            remove_owned_tree(&self.root);
        }
    }
}

#[test]
fn loop4_r4_test_fixture_refuses_occupied_root() {
    let sandbox = OwnedFixture::new("occupied-sandbox");
    let occupied = sandbox.root().join("existing");
    fs::create_dir(&occupied).unwrap();
    let sentinel = occupied.join("keep.txt");
    fs::write(&sentinel, b"keep").unwrap();

    let err = OwnedFixture::create_at(occupied.clone())
        .err()
        .expect("occupied fixture root must be refused");
    assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read(&sentinel).unwrap(), b"keep");
    assert!(!occupied.join(FIXTURE_MARKER).exists());
}
