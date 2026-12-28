// Inspect state files and replace them with synced, owner-only files.
use super::{MAX_BYTES, OWNER_ONLY_FILE, STATE_NOT_WRITTEN};
use crate::oflags::O_NOFOLLOW;
use crate::userfile;
use std::fs;
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

// What a write finds at ui.json: nothing, text to check, or bytes or a file kind no reader here takes.
pub(super) enum Target {
    Missing,
    Text(String),
    Bad,
}

// A link and a directory are refused, never renamed over, as read_write_target refuses them.
pub(super) fn write_target(path: &Path) -> Result<Target, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_symlink() => Err(format!(
            "{} is a symbolic link, so {STATE_NOT_WRITTEN}",
            path.display()
        )),
        Ok(meta) if meta.is_dir() => Err(format!(
            "{} is not a regular file, so {STATE_NOT_WRITTEN}",
            path.display()
        )),
        Ok(_) => match read_state(path) {
            Ok(text) => Ok(Target::Text(text)),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::InvalidData | std::io::ErrorKind::InvalidInput
                ) =>
            {
                Ok(Target::Bad)
            }
            // Unreadable for permission or I/O is not damage, so nothing is replaced over what may be fine.
            Err(_) => Err(format!(
                "{} could not be read, so {STATE_NOT_WRITTEN}",
                path.display()
            )),
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Target::Missing),
        Err(error) => Err(format!(
            "{} could not be inspected ({:?}), so {STATE_NOT_WRITTEN}",
            path.display(),
            error.kind()
        )),
    }
}

// A fifo never blocks the open, a device is never opened, and a file past MAX_BYTES or not UTF-8 is InvalidData.
pub(super) fn read_state(path: &Path) -> std::io::Result<String> {
    userfile::read_text(path, MAX_BYTES)
}

// A link, a device or an unreadable state file is refused, never renamed over; outcome names the document kept.
pub(crate) fn read_write_target(path: &Path, outcome: &str) -> Result<Option<String>, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(format!(
            "{} is a symbolic link, so {outcome}",
            path.display()
        )),
        Ok(meta) if !meta.file_type().is_file() => Err(format!(
            "{} is not a regular file, so {outcome}",
            path.display()
        )),
        // read() answers the shipped defaults for bytes it cannot read, so this rename would put a default document over whatever the operator wrote.
        // The open repeats both checks, since a link or a fifo can take the name after the look above.
        Ok(_) => crate::backend::regfile::read_bytes(path, MAX_BYTES, O_NOFOLLOW)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .map(Some)
            .ok_or_else(|| format!("{} could not be read, so {outcome}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!(
            "{} could not be inspected ({:?}), so {outcome}",
            path.display(),
            error.kind()
        )),
    }
}

// The step runs once the new bytes are synced and before they take the name, so a refused step leaves path as it was.
pub(super) fn replace_after(
    path: &Path,
    text: &str,
    step: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let tmp = PathBuf::from(format!("{}.{}.tmp", path.display(), std::process::id()));
    let _ = fs::remove_file(&tmp);
    let written = write_new(&tmp, text).and_then(|()| step()).and_then(|()| {
        fs::rename(&tmp, path).map_err(|e| {
            format!(
                "{} could not replace {} ({:?})",
                tmp.display(),
                path.display(),
                e.kind()
            )
        })
    });
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    } else {
        sync_parent(path);
    }
    written
}

fn sync_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(test)]
    if tests::force_err() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "simulated parent directory sync refusal",
        ));
    }
    fs::File::open(dir).and_then(|dir| dir.sync_all())
}

// Best effort: the rename already holds for readers, and a filesystem that refuses a directory fsync keeps it.
fn sync_parent(path: &Path) {
    let dir = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let result = sync_dir(dir);
    #[cfg(test)]
    tests::record_sync(dir, &result);
    let _ = result;
}

fn write_new(tmp: &Path, text: &str) -> Result<(), String> {
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    opts.mode(OWNER_ONLY_FILE);
    let mut file = opts
        .open(tmp)
        .map_err(|e| format!("{} could not be created ({:?})", tmp.display(), e.kind()))?;
    file.write_all(text.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|e| format!("{} could not be written ({:?})", tmp.display(), e.kind()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testdir::TestDir;
    use std::cell::RefCell;

    thread_local! {
        static SYNCED: RefCell<Vec<(PathBuf, bool)>> = const { RefCell::new(Vec::new()) };
        static FORCE_ERR: RefCell<bool> = const { RefCell::new(false) };
    }

    pub(super) fn force_err() -> bool {
        FORCE_ERR.with(|flag| *flag.borrow())
    }

    pub(super) fn record_sync(dir: &Path, result: &std::io::Result<()>) {
        SYNCED.with(|log| log.borrow_mut().push((dir.to_path_buf(), result.is_ok())));
    }

    fn take_synced() -> Vec<(PathBuf, bool)> {
        SYNCED.with(|log| std::mem::take(&mut *log.borrow_mut()))
    }

    #[test]
    fn replace_after_syncs_parent_only_on_success_and_ignores_sync_errors() {
        let dir = TestDir::new("uistore-sync-parent");
        let path = dir.join("ui.json");
        let _ = take_synced();

        assert!(replace_after(&path, "{\"a\":1}", || Ok(())).is_ok());
        assert_eq!(take_synced(), vec![(dir.path().to_path_buf(), true)]);
        assert_eq!(fs::read_to_string(&path).unwrap(), "{\"a\":1}");

        assert!(replace_after(&path, "{\"a\":2}", || Err("stop".into())).is_err());
        assert!(take_synced().is_empty(), "failed step skips parent sync");
        assert_eq!(fs::read_to_string(&path).unwrap(), "{\"a\":1}");

        FORCE_ERR.with(|flag| *flag.borrow_mut() = true);
        let outcome = replace_after(&path, "{\"a\":3}", || Ok(()));
        FORCE_ERR.with(|flag| *flag.borrow_mut() = false);
        assert!(outcome.is_ok(), "refused directory sync stays best effort");
        assert_eq!(take_synced(), vec![(dir.path().to_path_buf(), false)]);
        assert_eq!(fs::read_to_string(&path).unwrap(), "{\"a\":3}");

        sync_parent(&dir.join("missing/ui.json"));
        assert_eq!(
            take_synced(),
            vec![(dir.join("missing"), false)],
            "missing parent stays best effort"
        );
    }

    // Loop 5: whatever takes a document's name after the look at it is refused, never followed, waited on or read whole.
    #[test]
    fn a_document_is_read_bounded_and_never_through_a_link_or_a_fifo() {
        let dir = TestDir::new("uistore-bounded");
        let path = dir.join("shelf.json");
        assert_eq!(read_write_target(&path, "kept"), Ok(None));
        fs::write(&path, "{}").unwrap();
        assert_eq!(read_write_target(&path, "kept"), Ok(Some("{}".into())));
        fs::File::options().write(true).open(&path).unwrap().set_len(MAX_BYTES + 1).unwrap();
        assert!(read_write_target(&path, "kept").is_err_and(|e| e.contains("could not be read")));
        let (link, fifo) = (dir.join("link"), dir.join("fifo"));
        std::os::unix::fs::symlink(&path, &link).unwrap();
        crate::backend::fifotest::mkfifo(&fifo);
        for at in [link, fifo] {
            let opened = crate::backend::fifotest::within("a bounded read", move || {
                crate::backend::regfile::read_bytes(&at, 8, O_NOFOLLOW).is_ok()
            });
            assert!(!opened, "the open itself refuses it");
        }
    }
}
