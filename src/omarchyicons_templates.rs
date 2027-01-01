use super::{store::icon_err, FILE_MAX, FILE_MODE};
use crate::backend::regfile::open_if_regular_with_meta;
use crate::claims::shown_path;
use flea::executable_file::{copy_new, rename_new};
use sha2::{Digest, Sha256};
use std::fs::{self, DirBuilder};
use std::io::{self, ErrorKind, Read};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

pub(super) enum TemplateHash {
    Missing,
    Custom,
    Regular(String),
}

pub(super) fn inspect_regular_hash(path: &Path) -> Result<TemplateHash, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => {}
        Ok(_) => return Err(format!("icons: {} is not a regular file", shown_path(path))),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(TemplateHash::Missing),
        Err(e) => return Err(icon_err(path, "inspected", &e)),
    }
    let bytes = read_template(path).map_err(|e| icon_err(path, "read", &e))?;
    Ok(match bytes {
        Some(bytes) => TemplateHash::Regular(template_hash(&bytes)),
        None => TemplateHash::Custom,
    })
}

pub(super) fn template_hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn read_template(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let (mut file, meta) = open_if_regular_with_meta(path, crate::oflags::O_NOFOLLOW)?;
    if meta.len() > FILE_MAX {
        return Ok(None);
    }
    let bytes = read_capped(&mut file)?;
    let after = file.metadata()?;
    if (
        meta.mtime(),
        meta.mtime_nsec(),
        meta.ctime(),
        meta.ctime_nsec(),
    ) != (
        after.mtime(),
        after.mtime_nsec(),
        after.ctime(),
        after.ctime_nsec(),
    ) || meta.len() != after.len()
    {
        return Ok(None);
    }
    Ok(bytes)
}

pub(super) fn read_capped(reader: &mut impl Read) -> io::Result<Option<Vec<u8>>> {
    let mut bytes = Vec::new();
    reader.take(FILE_MAX + 1).read_to_end(&mut bytes)?;
    Ok((bytes.len() as u64 <= FILE_MAX).then_some(bytes))
}

pub(super) fn write_new(path: &Path, mut bytes: &[u8]) -> Result<bool, String> {
    let length = bytes.len() as u64;
    match copy_new(path, &mut bytes, length, FILE_MODE) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(icon_err(path, "written", &e)),
    }
}

pub(super) enum OwnedChange {
    Applied(Vec<u8>),
    Missing,
    Custom,
}

pub(super) struct Scratch(pub(super) PathBuf);

impl Scratch {
    pub(super) fn new(dir: &Path, shown: &Path) -> Result<Self, String> {
        let name = format!(
            ".flea-icons-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = dir.join(&name);
        DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .map_err(|e| icon_err(&shown.join(name), "created", &e))?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.0.join("replacement"));
        let _ = fs::remove_dir(&self.0);
    }
}

pub(super) fn change_owned(
    path: &Path,
    expected: &str,
    replacement: Option<&[u8]>,
) -> Result<OwnedChange, String> {
    let dir = path
        .parent()
        .ok_or_else(|| format!("icons: no parent for {}", shown_path(path)))?;
    if !super::store::check_existing_dir(dir)? {
        return Ok(OwnedChange::Missing);
    }
    let scratch = Scratch::new(dir, dir)?;
    let staged = scratch.0.join("replacement");
    if let Some(mut bytes) = replacement {
        let length = bytes.len() as u64;
        copy_new(&staged, &mut bytes, length, FILE_MODE)
            .map_err(|e| icon_err(path, "written", &e))?;
    }
    let held = scratch.0.join("original");
    // Move the entry before checking it, so a later save at the public path cannot be removed.
    match fs::rename(path, &held) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(OwnedChange::Missing),
        Err(e) => return Err(icon_err(path, "claimed", &e)),
    }
    match change_held(&held, path, expected, replacement.map(|_| staged.as_path())) {
        Ok(Some(change)) => {
            let _ = fs::remove_file(&held);
            Ok(change)
        }
        result => {
            restore_held(&held, path)?;
            result.map(|_| OwnedChange::Custom)
        }
    }
}

fn change_held(
    held: &Path,
    path: &Path,
    expected: &str,
    staged: Option<&Path>,
) -> Result<Option<OwnedChange>, String> {
    let meta = held
        .symlink_metadata()
        .map_err(|e| icon_err(path, "inspected", &e))?;
    if !meta.is_file() {
        return Ok(None);
    }
    let bytes = read_template(held).map_err(|e| icon_err(path, "read", &e))?;
    let Some(bytes) = bytes.filter(|bytes| template_hash(bytes) == expected) else {
        return Ok(None);
    };
    let change = match staged.map(|staged| rename_new(staged, path)) {
        None | Some(Ok(())) => OwnedChange::Applied(bytes),
        Some(Err(e)) if e.kind() == ErrorKind::AlreadyExists => OwnedChange::Custom,
        Some(Err(e)) => return Err(icon_err(path, "written", &e)),
    };
    Ok(Some(change))
}

fn restore_held(held: &Path, path: &Path) -> Result<(), String> {
    rename_new(held, path).map_err(|e| {
        format!(
            "{}. The saved template is at {}",
            icon_err(path, "restored", &e),
            shown_path(held)
        )
    })?;
    // The hard-link fallback leaves the original name in the scratch directory.
    match fs::remove_file(held) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(icon_err(held, "removed", &e)),
    }
}
