pub(crate) struct Scratch(std::path::PathBuf);

const MARKER: &str = ".flea-test-sandbox";

impl Scratch {
    pub(crate) fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let path = self.path();
        assert!(path.is_absolute() && !path.as_os_str().is_empty());
        assert_eq!(path.parent(), Some(std::path::Path::new("/tmp")));
        assert_eq!(path.canonicalize().unwrap(), path);
        assert!(std::fs::symlink_metadata(path.join(MARKER))
            .unwrap()
            .is_file());
        std::fs::remove_dir_all(path).unwrap();
    }
}

pub(crate) fn scratch(name: &str) -> Scratch {
    assert!(!name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
    let output = std::process::Command::new("/usr/bin/mktemp")
        .args(["-d", "--", &format!("/tmp/flea-dirwake-{name}.XXXXXXXX")])
        .output()
        .unwrap();
    assert!(output.status.success());
    let path = std::path::PathBuf::from(String::from_utf8(output.stdout).unwrap().trim());
    assert!(path.is_absolute() && !path.as_os_str().is_empty());
    std::fs::write(path.join(MARKER), "directory wake fixture\n").unwrap();
    Scratch(path)
}
