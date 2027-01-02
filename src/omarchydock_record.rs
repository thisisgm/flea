use crate::backend::regfile::open_if_regular_with_meta;
use crate::claims::shown_path;
use crate::error::io_message;
use crate::userfile::{remove_file_versioned, replace_file_versioned, FileVersion, VersionError};
use std::ffi::OsString;
use std::fs;
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[path = "omarchydock_record_fmt.rs"]
mod fmt;

#[cfg(test)]
pub(super) use fmt::NO_LEGACY_ICON;
pub(super) use fmt::{pins_digest, reconcile_record, DockRecord, Reconciled, MARK};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

pub(super) const RECORD: &str = "default-dock.txt";
const RECORD_MAX: u64 = 1024;
const RECORD_MODE: u32 = 0o644;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct LoadedRecord {
    pub(super) record: DockRecord,
    pub(super) version: FileVersion,
}

fn version_from_meta(real_path: PathBuf, meta: &fs::Metadata) -> FileVersion {
    let mode = meta.permissions().mode() & 0o7777;
    FileVersion {
        was_symlink: false,
        mode,
        real_path,
        dev: meta.dev(),
        ino: meta.ino(),
        len: meta.len(),
        mtime: meta.mtime(),
        mtime_nsec: meta.mtime_nsec(),
    }
}

fn verify_record_version(path: &Path, expected: &FileVersion) -> Result<(), String> {
    let conflict = |reason: &str| format!("dock: could not replace {}: {reason}", shown_path(path));
    let map_missing = |p: &Path, action: &str, e: io::Error| {
        if e.kind() == ErrorKind::NotFound {
            conflict("file was removed concurrently; left untouched")
        } else {
            path_error(p, action, &e)
        }
    };
    let lmeta = fs::symlink_metadata(path).map_err(|e| map_missing(path, "read", e))?;
    if !lmeta.is_file() {
        return Err(conflict(
            "path file type changed concurrently; left untouched",
        ));
    }
    let real = fs::canonicalize(path).map_err(|e| map_missing(path, "resolved", e))?;
    if real != expected.real_path {
        return Err(conflict("path target changed concurrently; left untouched"));
    }
    let meta = fs::metadata(&real).map_err(|e| map_missing(&real, "read", e))?;
    if !meta.is_file()
        || version_from_meta(real.clone(), &lmeta) != *expected
        || version_from_meta(real, &meta) != *expected
    {
        return Err(conflict(
            "file was replaced or modified concurrently; left untouched",
        ));
    }
    Ok(())
}

pub(super) fn capture_version(path: &Path, meta: &fs::Metadata) -> Result<FileVersion, String> {
    let replaced = || format!("dock: {} was replaced while reading", shown_path(path));
    let real_path = fs::canonicalize(path).map_err(|e| path_error(path, "read", &e))?;
    let lmeta = fs::symlink_metadata(path).map_err(|e| path_error(path, "read", &e))?;
    let real_meta = fs::metadata(&real_path).map_err(|e| path_error(path, "read", &e))?;
    if !lmeta.is_file()
        || (lmeta.dev(), lmeta.ino()) != (meta.dev(), meta.ino())
        || (real_meta.dev(), real_meta.ino()) != (meta.dev(), meta.ino())
    {
        return Err(replaced());
    }
    Ok(version_from_meta(real_path, meta))
}

// Sample: "# Written by `flea --default`; `flea --default off` removes it.\nfolio\n"
pub(super) fn read_record(path: &Path) -> Result<Option<LoadedRecord>, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => {}
        Ok(_) => return Err(format!("dock: {} is not a regular file", shown_path(path))),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(path_error(path, "read", &e)),
    }
    let (file, meta) = open_if_regular_with_meta(path, crate::oflags::O_NOFOLLOW)
        .map_err(|e| path_error(path, "read", &e))?;
    let mut text = String::new();
    if meta.len() > RECORD_MAX
        || file
            .take(RECORD_MAX + 1)
            .read_to_string(&mut text)
            .map_err(|e| path_error(path, "read", &e))? as u64
            > RECORD_MAX
    {
        return Err(format!(
            "dock: {} could not be read: larger than {RECORD_MAX} bytes",
            shown_path(path)
        ));
    }
    let record = fmt::parse_record(path, &text)?;
    let version = capture_version(path, &meta)?;
    Ok(Some(LoadedRecord { record, version }))
}

pub(super) fn settle_record(path: &Path, pins: &[String]) -> Result<Option<String>, String> {
    let Some(existing) = read_record(path)? else {
        return Ok(None);
    };
    match &existing.record {
        DockRecord::Confirmed { .. } => Ok(existing.record.legacy_id().map(str::to_owned)),
        DockRecord::PendingCoPin { .. } => match reconcile_record(&existing.record, pins) {
            Reconciled::Confirmed(id, _) | Reconciled::Fallback(Some(id)) => {
                store_record(
                    path,
                    &DockRecord::confirmed(id.to_owned(), false),
                    Some(&existing),
                )?;
                Ok(None)
            }
            Reconciled::Fallback(None) => {
                remove_record(path, &existing.version)?;
                Ok(None)
            }
        },
    }
}

struct TempFile(Option<PathBuf>);

impl Drop for TempFile {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = fs::remove_file(path);
        }
    }
}

#[cfg(test)]
type AfterCreateHook = Box<dyn FnMut(&Path)>;
#[cfg(test)]
thread_local! {
    static AFTER_CREATE_PUBLISH: std::cell::RefCell<Option<AfterCreateHook>> = const { std::cell::RefCell::new(None) };
}
#[cfg(test)]
pub(super) struct AfterCreatePublishGuard(Option<AfterCreateHook>);
#[cfg(test)]
impl Drop for AfterCreatePublishGuard {
    fn drop(&mut self) {
        let prev = self.0.take();
        AFTER_CREATE_PUBLISH.with(|slot| *slot.borrow_mut() = prev);
    }
}
#[cfg(test)]
pub(super) fn on_after_create_publish(
    hook: impl FnMut(&Path) + 'static,
) -> AfterCreatePublishGuard {
    AfterCreatePublishGuard(AFTER_CREATE_PUBLISH.with(|s| s.borrow_mut().replace(Box::new(hook))))
}
#[cfg(test)]
fn run_after_create_publish(path: &Path) {
    AFTER_CREATE_PUBLISH.with(|s| {
        if let Some(hook) = s.borrow_mut().as_mut() {
            hook(path);
        }
    });
}

fn save_record_error(path: &Path, detail: impl std::fmt::Display) -> String {
    format!(
        "dock: could not save undo record: {}: {detail}",
        shown_path(path)
    )
}

fn create_sibling_temp(path: &Path, text: &str) -> Result<(TempFile, fs::Metadata), String> {
    for _ in 0..32 {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let mut raw = OsString::from(path.as_os_str());
        raw.push(format!(".{}.{seq}.tmp", std::process::id()));
        let tmp = PathBuf::from(raw);
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(RECORD_MODE)
            .open(&tmp)
        {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(save_record_error(path, e)),
            Ok(mut file) => {
                let guard = TempFile(Some(tmp));
                file.write_all(text.as_bytes())
                    .map_err(|e| save_record_error(path, e))?;
                let meta = file.metadata().map_err(|e| save_record_error(path, e))?;
                return Ok((guard, meta));
            }
        }
    }
    Err(save_record_error(
        path,
        "could not allocate a unique temporary file",
    ))
}

fn create_record(path: &Path, text: &str) -> Result<FileVersion, String> {
    let name = path
        .file_name()
        .ok_or_else(|| save_record_error(path, "missing file name"))?;
    let (mut guard, meta) = create_sibling_temp(path, text)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let real_path = fs::canonicalize(parent)
        .map_err(|e| save_record_error(path, e))?
        .join(name);
    let staged = version_from_meta(real_path, &meta);
    let tmp = guard.0.as_deref().unwrap_or(Path::new(""));
    match flea::executable_file::rename_new(tmp, path) {
        Ok(()) => {
            if fs::symlink_metadata(tmp)
                .is_ok_and(|m| m.dev() == meta.dev() && m.ino() == meta.ino())
            {
                let _ = fs::remove_file(tmp);
            }
            guard.0 = None;
        }
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            return Err(format!(
                "dock: could not replace {}: file was created concurrently; left untouched",
                shown_path(path)
            ));
        }
        Err(e) => return Err(save_record_error(path, e)),
    }
    #[cfg(test)]
    run_after_create_publish(path);
    verify_record_version(path, &staged)?;
    Ok(staged)
}

pub(super) fn store_record(
    path: &Path,
    next: &DockRecord,
    previous: Option<&LoadedRecord>,
) -> Result<LoadedRecord, String> {
    if let Some(prev) = previous
        && prev.record == *next
    {
        verify_record_version(path, &prev.version)?;
        return Ok(prev.clone());
    }
    let text = fmt::format_record(next);
    let version = match previous {
        Some(prev) => {
            replace_file_versioned(path, &prev.version, &text, None).map_err(|err| match err {
                VersionError::Conflict(msg) => {
                    format!("dock: could not replace {}: {msg}", shown_path(path))
                }
                VersionError::Io(msg) => format!("dock: {msg}"),
            })?
        }
        None => create_record(path, &text)?,
    };
    Ok(LoadedRecord {
        record: next.clone(),
        version,
    })
}

pub(super) fn remove_record(path: &Path, expected: &FileVersion) -> Result<(), String> {
    remove_file_versioned(path, expected).map_err(|err| match err {
        VersionError::Conflict(msg) => {
            format!("dock: {} could not be removed: {msg}", shown_path(path))
        }
        VersionError::Io(msg) => format!("dock: {msg}"),
    })
}

pub(super) fn path_error(path: &Path, action: &str, error: &io::Error) -> String {
    format!(
        "dock: {} could not be {action}: {}",
        shown_path(path),
        io_message(error)
    )
}
