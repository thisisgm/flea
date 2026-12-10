use std::ffi::OsStr;
use std::path::{Path, PathBuf};

// FLEA_UDISKS overrides the bundled and packaged helpers.
const HELPER_PATH: &str = "/usr/lib/flea/flea-udisks";

pub(crate) fn helper_path() -> PathBuf {
    let exe = std::env::current_exe().ok();
    let manual = std::env::var_os("FLEA_UDISKS");
    helper_path_for(exe.as_deref(), manual.as_deref())
}

fn helper_path_for(exe: Option<&Path>, manual: Option<&OsStr>) -> PathBuf {
    flea::install_paths::helper_program_for(exe, manual, "flea-udisks", HELPER_PATH)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testdir::TestDir;

    #[test]
    fn udisks_override_then_bundled_non_utf8_path_then_packaged_fallback() -> std::io::Result<()> {
        use std::{fs, os::unix::ffi::OsStrExt};

        let root = TestDir::new("udisks-helper");
        let prefix = root.path().join(OsStr::from_bytes(b"prefix-\xff"));
        let exe = prefix.join("bin/flea");
        let bundled = prefix.join("lib/flea/flea-udisks");
        fs::create_dir_all(prefix.join("bin"))?;
        fs::write(&exe, "")?;
        fs::create_dir_all(prefix.join("lib/flea"))?;
        let stub = root.script(
            "stub",
            "#!/bin/sh\nprintf '%s' '{\"drives\":[{\"dev\":\"sda\",\"system\":false}]}'\n",
        );
        fs::rename(stub, &bundled)?;

        let resolve = |value| helper_path_for(Some(&exe), value);
        let manual = OsStr::new("/fixture/udisks");
        assert_eq!(resolve(Some(manual)), Path::new(manual));
        assert_eq!(resolve(Some(OsStr::new(""))), bundled);
        let helper = resolve(None);
        assert_eq!(helper, bundled);
        assert!(super::super::confirm_at(
            helper,
            "sda",
            std::time::Duration::from_secs(2)
        ));
        fs::remove_file(&bundled)?;
        assert_eq!(resolve(None), Path::new(HELPER_PATH));
        Ok(())
    }
}
