//! Hold the udiskie config privately while deciding whether Flea can remove it.
use crate::backend::regfile::open_if_regular;
use crate::error::io_message;
use crate::oflags::O_NOFOLLOW;
use crate::userfile::shown;
use std::ffi::{c_char, CString};
use std::fs::{self, Metadata};
use std::io::{self, Read};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);
const AT_FDCWD: i32 = -100;
const RENAME_NOREPLACE: u32 = 1;

unsafe extern "C" {
    fn renameat2(
        from_dir: i32,
        from: *const c_char,
        to_dir: i32,
        to: *const c_char,
        flags: u32,
    ) -> i32;
}

pub(super) fn remove_owned(
    dir: &Path,
    path: &Path,
    original: &Metadata,
    want: &str,
) -> Result<bool, String> {
    let claim = dir.join(format!(
        ".flea-release-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&claim)
        .map_err(|e| format!("{} could not be created: {}", shown(&claim), io_message(&e)))?;
    let held = claim.join(super::YAML);
    let removed = match fs::rename(path, &held) {
        Ok(()) => {
            let removed = remove_claimed(&held, original, want);
            if !matches!(removed, Ok(true)) {
                restore(&held, path).map_err(|e| {
                    format!(
                        "{} could not be restored ({}). The saved config is at {}",
                        shown(path),
                        io_message(&e),
                        shown(&held)
                    )
                })?;
            }
            removed
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    };
    let _ = fs::remove_dir(&claim);
    removed.map_err(|e| format!("{} could not be removed: {}", shown(path), io_message(&e)))
}

fn remove_claimed(held: &Path, original: &Metadata, want: &str) -> io::Result<bool> {
    let meta = held.symlink_metadata()?;
    if (meta.dev(), meta.ino()) != (original.dev(), original.ino()) {
        return Ok(false);
    }
    let mut text = Vec::new();
    open_if_regular(held, O_NOFOLLOW)?
        .take(want.len() as u64 + 1)
        .read_to_end(&mut text)?;
    if text != want.as_bytes() {
        return Ok(false);
    }
    fs::remove_file(held)?;
    Ok(true)
}

fn restore(held: &Path, path: &Path) -> io::Result<()> {
    let from = CString::new(held.as_os_str().as_bytes())?;
    let to = CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: both paths are NUL-terminated and RENAME_NOREPLACE cannot overwrite the destination.
    let status = unsafe {
        renameat2(AT_FDCWD, from.as_ptr(), AT_FDCWD, to.as_ptr(), RENAME_NOREPLACE)
    };
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testdir::TestDir;

    #[test]
    fn a_second_editor_save_keeps_both_configs() {
        let dir = TestDir::new("udiskierule-restore-conflict");
        let held = dir.file("held.yml", "first editor save");
        let config = dir.file("config.yml", "second editor save");

        assert_eq!(
            restore(&held, &config)
                .expect_err("restore refuses an occupied path")
                .kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read_to_string(config).unwrap(), "second editor save");
        assert_eq!(fs::read_to_string(held).unwrap(), "first editor save");
    }

    #[test]
    fn long_config_paths_stay_bounded_in_release_errors() {
        let dir = TestDir::new("udiskierule-long-path");
        let base = dir.path().to_str().unwrap();
        let slashes = 4075usize.saturating_sub(base.len() + "config".len());
        let cfg = std::path::PathBuf::from(format!("{base}{}config", "/".repeat(slashes)));
        assert_eq!(cfg.to_str().unwrap().len(), 4075);
        let udir = cfg.join("udiskie");
        fs::create_dir_all(udir.join("config.yml")).unwrap();
        let err = super::super::release_in(&udir).expect_err("directory config.yml must fail");
        assert!(err.len() < 320, "len={}", err.len());
        assert!(err.contains("could not be read"), "{err}");
        assert!(err.contains("not a regular file"), "{err}");
    }
}
