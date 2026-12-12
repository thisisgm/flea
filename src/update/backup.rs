use crate::{jsondoc, uischema, uistore, userfile};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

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
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    let backup = path.with_file_name(format!("ui.json.{stamp}.pre-downgrade.bak"));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&backup)?;
    if let Err(error) = file
        .write_all(contents.as_bytes())
        .and_then(|()| file.sync_all())
    {
        let _ = fs::remove_file(&backup);
        return Err(error);
    }
    Ok(Some(backup))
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
