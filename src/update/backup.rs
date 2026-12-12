use crate::backend::regfile;
use crate::oflags::{O_DIRECTORY, O_NOFOLLOW};
use crate::{jsondoc, uischema, uistore, userfile};
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const BACKUP_PREFIX: &str = "ui.json.";
const BACKUP_SUFFIX: &str = ".pre-downgrade.bak";

fn state_path() -> Result<PathBuf, String> {
    Ok(uistore::state_home()?.join("flea/ui.json"))
}

pub(super) fn needed(target: Option<u32>) -> Result<bool, &'static str> {
    let path = state_path().map_err(|_| "could not locate ui.json for the Stable backup check")?;
    Ok(backup_contents(&path, target).map_or(true, |contents| contents.is_some()))
}

fn backup_contents(path: &Path, target: Option<u32>) -> io::Result<Option<String>> {
    let contents = match userfile::read_text(path, uistore::MAX_BYTES) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if let Some(target) = target {
        if jsondoc::parse(&contents)
            .ok()
            .and_then(state_version)
            .is_some_and(|v| v <= f64::from(target))
        {
            return Ok(None);
        }
    }
    Ok(Some(contents))
}

// Sample input: {"stateVersion":4,"updates":{"channel":"nightly"}}.
fn state_version(doc: jsondoc::Json) -> Option<f64> {
    doc.as_object()?;
    match doc.get(uischema::STATE_VERSION) {
        None => Some(0.0),
        Some(value) => value
            .as_f64()
            .filter(|v| v.is_finite() && *v >= 0.0 && v.fract() == 0.0),
    }
}

pub(super) fn save(target: Option<u32>) -> Result<Option<PathBuf>, String> {
    save_at(&state_path()?, target).map_err(|error| {
        format!(
            "could not back up ui.json before switching to Stable ({})",
            error.kind()
        )
    })
}

fn save_at(path: &Path, target: Option<u32>) -> io::Result<Option<PathBuf>> {
    let Some(contents) = backup_contents(path, target)? else {
        return Ok(None);
    };
    let dir = path.with_file_name("");
    let directory = OpenOptions::new()
        .read(true)
        .custom_flags(O_DIRECTORY)
        .open(&dir)?;
    // Serialize matching and publishing across updaters without creating a lock file.
    uistore::lock_exclusive(&directory)?;
    let contents = contents.as_bytes();
    for entry in fs::read_dir(&dir)?.flatten() {
        let name = entry.file_name();
        let name = name.as_encoded_bytes();
        if name.starts_with(BACKUP_PREFIX.as_bytes())
            && name.ends_with(BACKUP_SUFFIX.as_bytes())
            && entry.file_type().is_ok_and(|kind| kind.is_file())
        {
            let backup = entry.path();
            if matches_backup(&backup, contents).unwrap_or(false) {
                directory.sync_all()?;
                return Ok(Some(backup));
            }
        }
    }
    let backup = write_backup(&dir, contents)?;
    directory.sync_all()?;
    Ok(Some(backup))
}

fn matches_backup(path: &Path, contents: &[u8]) -> io::Result<bool> {
    let (mut file, metadata) = regfile::open_if_regular_with_meta(path, O_NOFOLLOW)?;
    if metadata.len() != contents.len() as u64 {
        return Ok(false);
    }
    let mut buffer = [0; 8192];
    for expected in contents.chunks(buffer.len()) {
        let actual = &mut buffer[..expected.len()];
        file.read_exact(actual)?;
        if actual != expected {
            return Ok(false);
        }
    }
    if file.read(&mut buffer[..1])? != 0 {
        return Ok(false);
    }
    // Older versions wrote directly to the final name and could exit before syncing it.
    file.as_file().sync_all()?;
    Ok(true)
}

fn write_backup(dir: &Path, contents: &[u8]) -> io::Result<PathBuf> {
    let mut stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    let backup = loop {
        let path = dir.join(format!("{BACKUP_PREFIX}{stamp}{BACKUP_SUFFIX}"));
        match path.symlink_metadata() {
            Err(error) if error.kind() == io::ErrorKind::NotFound => break path,
            Err(error) => return Err(error),
            Ok(_) => stamp += 1,
        }
    };
    let temp = backup.with_extension(format!("{}.tmp", std::process::id()));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&temp)?;
    if let Err(error) = file
        .write_all(contents)
        .and_then(|()| file.sync_all())
        .and_then(|()| fs::rename(&temp, &backup))
    {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    Ok(backup)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testdir::TestDir;

    #[test]
    fn update_downgrade_backup_preserves_exact_state_and_only_copies_when_needed() {
        let root = TestDir::new("update-backup");
        let contents = "{\"stateVersion\":6,\"future\":true}\n";
        let path = root.file("ui.json", contents);
        assert_eq!(save_at(&path, Some(6)).unwrap(), None);
        assert_eq!(save_at(&root.join("absent"), Some(5)).unwrap(), None);
        for target in [None, Some(5)] {
            let backup = save_at(&path, target).unwrap().unwrap();
            assert_ne!(backup, path);
            assert_eq!(fs::read_to_string(&backup).unwrap(), contents);
            assert_eq!(fs::read_to_string(&path).unwrap(), contents);
            fs::write(&path, "changed").unwrap();
            assert_eq!(fs::read_to_string(&backup).unwrap(), contents);
            fs::write(&path, contents).unwrap();
        }
        assert_eq!(fs::read_to_string(path).unwrap(), contents);
    }

    #[test]
    fn update_downgrade_backup_reuses_retries_and_keeps_distinct_versions() {
        let root = TestDir::new("update-backup-retry");
        let path = root.file("ui.json", "first\n");
        let first = save_at(&path, None).unwrap().unwrap();
        for _ in 0..2 {
            assert_eq!(save_at(&path, None).unwrap().unwrap(), first);
        }
        fs::write(&path, "second\n").unwrap();
        let second = save_at(&path, None).unwrap().unwrap();
        assert_ne!(first, second);
        assert_eq!(fs::read_to_string(&first).unwrap(), "first\n");
        assert_eq!(fs::read_to_string(&second).unwrap(), "second\n");
        assert_eq!(save_at(&path, None).unwrap().unwrap(), second);
        assert_eq!(backup_count(root.path()), 2);
    }

    #[test]
    fn update_downgrade_backup_skips_incomplete_corrupt_and_linked_files() {
        let root = TestDir::new("update-backup-invalid");
        let contents = "current\n";
        let path = root.file("ui.json", contents);
        let partial = root.file("ui.json.1.pre-downgrade.bak", "current");
        let corrupt = root.file("ui.json.2.pre-downgrade.bak", "corrupt\n");
        let link = root.join("ui.json.3.pre-downgrade.bak");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        let directory = root.dir("ui.json.4.pre-downgrade.bak");
        let backup = save_at(&path, None).unwrap().unwrap();
        assert!(![&partial, &corrupt, &link, &directory].contains(&&backup));
        assert_eq!(fs::read_to_string(&backup).unwrap(), contents);
        assert_eq!(fs::read_to_string(partial).unwrap(), "current");
        assert_eq!(fs::read_to_string(corrupt).unwrap(), "corrupt\n");
        assert!(link.is_symlink());
        assert!(directory.is_dir());
        assert_eq!(save_at(&path, None).unwrap().unwrap(), backup);
        assert_eq!(backup_count(root.path()), 3);
    }

    #[test]
    fn update_downgrade_backup_concurrent_saves_share_one_copy() {
        let root = TestDir::new("update-backup-concurrent");
        let path = root.file("ui.json", "same\n");
        let start = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            let save = || {
                start.wait();
                save_at(&path, None).unwrap().unwrap()
            };
            let other = scope.spawn(save);
            assert_eq!(save(), other.join().unwrap());
        });
        assert_eq!(backup_count(root.path()), 1);
    }

    fn backup_count(dir: &Path) -> usize {
        fs::read_dir(dir)
            .unwrap()
            .map(Result::unwrap)
            .filter(|entry| {
                entry.file_type().unwrap().is_file()
                    && entry
                        .file_name()
                        .as_encoded_bytes()
                        .ends_with(BACKUP_SUFFIX.as_bytes())
            })
            .count()
    }

    #[test]
    fn update_downgrade_backup_distinguishes_legacy_and_invalid_versions() {
        let root = TestDir::new("update-backup-version");
        let path = root.file("ui.json", r#"{"updates":{"autoCheck":true}}"#);
        assert_eq!(save_at(&path, Some(5)).unwrap(), None);
        for invalid in ["null", r#""4""#, "-1", "1.5"] {
            let contents = format!(r#"{{"stateVersion":{invalid}}}"#);
            fs::write(&path, &contents).unwrap();
            let backup = save_at(&path, Some(5)).unwrap().unwrap();
            assert_eq!(fs::read_to_string(backup).unwrap(), contents);
        }
    }
}
