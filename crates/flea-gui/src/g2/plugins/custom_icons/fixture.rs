use std::{fs, path::PathBuf, process::Command};

pub(super) struct Fixture(pub(super) PathBuf);

impl Fixture {
    pub(super) fn new() -> Self {
        let temp = std::env::temp_dir().canonicalize().unwrap();
        let home = flea::userfile::home().unwrap().canonicalize().unwrap();
        assert!(temp.is_absolute() && !temp.starts_with(home));
        let output = Command::new("mktemp")
            .arg("-d")
            .arg(temp.join("flea-custom-icons.XXXXXXXX"))
            .output()
            .unwrap();
        assert!(output.status.success());
        let path = PathBuf::from(String::from_utf8(output.stdout).unwrap().trim());
        fs::write(path.join(".fixture"), "").unwrap();
        Self(path)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if self.0.is_absolute() && self.0.join(".fixture").is_file() {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}
