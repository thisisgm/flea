// A recovery record is locked before its item moves, and survives if the process dies while holding it.
use super::super::ItemIdentity;
use super::super::privatedir::{PrivateDir, exclusive, owner_only};
use crate::backend::copyfile::{held_path, open_dir};
use crate::backend::undocodec::{checked_path, decode_identity, identity, obj, s};
use crate::error::from_io;
use crate::jsondoc;
use flea::bytename::ExactText as _;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);
const PREFIX: &str = "claim-";
const STAGE_HINT: &str = "user.flea.copy-stage";
const MAX_RECORD: u64 = 65536;

struct Claim {
    source: PathBuf,
    staged: PathBuf,
    source_dir: ItemIdentity,
    staged_dir: ItemIdentity,
    item: ItemIdentity,
}

pub(super) struct Record {
    file: File,
    path: PathBuf,
    keep: bool,
}

fn root() -> Option<PathBuf> {
    crate::userfile::env_dir("FLEA_UNDO_DIR")
        .or_else(|| {
            crate::userfile::state_home()
                .ok()
                .map(|state| state.join("flea"))
        })
        .filter(|path| path.is_absolute())
        .map(|path| path.join("copy-claims"))
}

fn owner_dir(path: &Path) -> io::Result<File> {
    let dir = open_dir(path)?;
    if !owner_only(&dir.metadata()?) {
        return Err(ErrorKind::PermissionDenied.into());
    }
    Ok(dir)
}

// One directory open and mkdir per undo pass, even when the directory is unusable.
#[derive(Default)]
pub(super) struct Directory(Option<io::Result<File>>);

impl Directory {
    fn open(&mut self) -> io::Result<&File> {
        self.0.get_or_insert_with(|| {
            let root = root().ok_or(ErrorKind::Unsupported)?;
            DirBuilder::new().recursive(true).mode(0o700).create(&root)?;
            owner_dir(&root)
        }).as_ref().map_err(|error| io::Error::new(error.kind(), error.to_string()))
    }
}

impl Record {
    pub(super) fn prepare(
        directory: &mut Directory,
        private: &PrivateDir,
        expected: &ItemIdentity,
    ) -> io::Result<Option<Self>> {
        // Library tests own their fixtures and do not share the desktop's recovery directory.
        if cfg!(test) {
            return Ok(None);
        }
        let dir = directory.open()?;
        let (from, staged) = private.recovery_paths()?;
        let claim = Claim {
            source: from,
            staged,
            source_dir: ItemIdentity::record(
                &private
                    .beside()
                    .parent()
                    .ok_or(ErrorKind::InvalidInput)?
                    .metadata()?,
            ),
            staged_dir: ItemIdentity::record(
                &private
                    .item()
                    .parent()
                    .ok_or(ErrorKind::InvalidInput)?
                    .metadata()?,
            ),
            item: expected.clone(),
        };
        for _ in 0..16 {
            let next = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!("{PREFIX}{}-{next}", std::process::id());
            let path = held_path(dir).join(&name);
            // Exclude the scanner until the new file is locked. Release the directory before writing or touching a mount.
            dir.lock_shared()?;
            let opened = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&path)
                .map(|file| Self { path, file, keep: false })
                .and_then(|record| {
                    record.file.lock()?;
                    Ok(record)
                });
            let _ = crate::uistore::unlock(dir);
            let record = match opened {
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                result => result?,
            };
            let tip = jsondoc::render_compact(&obj(vec![
                ("staged", s(&claim.staged.exact_text())),
                ("staged_dir", identity(&claim.staged_dir)),
            ]));
            // An atomic hint lets recovery clean an empty stage even if the subsequent write is torn.
            rustix::fs::fsetxattr(&record.file, STAGE_HINT, tip.as_bytes(), rustix::fs::XattrFlags::empty())?;
            (&record.file).write_all(claim.encode().as_bytes())?;
            return Ok(Some(record));
        }
        Err(ErrorKind::AlreadyExists.into())
    }

    pub(super) fn keep(&mut self) {
        self.keep = true;
    }
}

impl Drop for Record {
    fn drop(&mut self) {
        if !self.keep {
            let _ = fs::remove_file(&self.path);
        }
    }
}

impl Claim {
    fn encode(&self) -> String {
        jsondoc::render_compact(&obj(vec![
            ("source", s(&self.source.exact_text())),
            ("staged", s(&self.staged.exact_text())),
            ("source_dir", identity(&self.source_dir)),
            ("staged_dir", identity(&self.staged_dir)),
            ("item", identity(&self.item)),
        ]))
    }

    fn decode(file: &File) -> Option<Self> {
        let mut text = String::new();
        file.take(MAX_RECORD).read_to_string(&mut text).ok()?;
        let doc = jsondoc::parse(&text).ok()?;
        Some(Self {
            source: checked_path(doc.get("source")?)?,
            staged: checked_path(doc.get("staged")?)?,
            source_dir: decode_identity(doc.get("source_dir")?)?,
            staged_dir: decode_identity(doc.get("staged_dir")?)?,
            item: decode_identity(doc.get("item")?)?,
        })
    }

    fn restore(self) -> io::Result<Option<PathBuf>> {
        let from_parent = self.source.parent().ok_or(ErrorKind::InvalidInput)?;
        let stage_at = self.staged.parent().ok_or(ErrorKind::InvalidInput)?;
        let stage_dir = match owner_dir(stage_at) {
            Err(e) if e.kind() == ErrorKind::NotFound => {
                // Missing inside the original parent means cleaned. A missing/replaced parent could have moved with the payload.
                if !self.source_dir.same_item(&ItemIdentity::record(&open_dir(from_parent)?.metadata()?))
                    || stage_at.parent() != Some(from_parent)
                {
                    return Err(io::Error::other("a recovery folder changed"));
                }
                return Ok(None);
            }
            result => result?,
        };
        if !self.staged_dir.same_item(&ItemIdentity::record(&stage_dir.metadata()?)) {
            return Err(io::Error::other("a recovery folder changed"));
        }
        let leaf = self.staged.file_name().ok_or(ErrorKind::InvalidInput)?;
        let at = held_path(&stage_dir).join(leaf);
        let restored = match at.symlink_metadata() {
            Ok(meta) => {
                let current = ItemIdentity::record(&meta);
                if !(self.item.unedited(&current) || self.item.is_dir() && self.item.same_item(&current)) {
                    return Err(io::Error::other("the claimed item changed"));
                }
                let from_dir = open_dir(from_parent)?;
                if !self.source_dir.same_item(&ItemIdentity::record(&from_dir.metadata()?)) {
                    return Err(io::Error::other("a recovery folder changed"));
                }
                let public = held_path(&from_dir).join(self.source.file_name().ok_or(ErrorKind::InvalidInput)?);
                exclusive(&at, &public)?;
                true
            }
            Err(e) if e.kind() == ErrorKind::NotFound => false,
            Err(e) => return Err(e),
        };
        clean_stage(stage_at, &self.staged_dir);
        Ok(restored.then_some(self.source))
    }
}

fn clean_stage(stage: &Path, expected: &ItemIdentity) {
    let Some((parent, name)) = stage.parent().zip(stage.file_name()) else { return };
    if let Ok(parent) = owner_dir(parent) {
        let at = held_path(&parent).join(name);
        if at.symlink_metadata().is_ok_and(|meta| expected.same_item(&ItemIdentity::record(&meta))) {
            let _ = fs::remove_dir(at);
        }
    }
}

fn clean_partial(file: &File) {
    let read = || {
        let mut bytes = Vec::with_capacity(8192);
        let (hint, _) = rustix::fs::fgetxattr(file, STAGE_HINT, bytes.spare_capacity_mut()).ok()?;
        let doc = jsondoc::parse(std::str::from_utf8(hint).ok()?).ok()?;
        Some((checked_path(doc.get("staged")?)?, decode_identity(doc.get("staged_dir")?)?))
    };
    if let Some((item, identity)) = read()
        && let Some(stage) = item.parent()
    {
        // A torn record was never used to claim a name. Remove only the recorded empty directory.
        clean_stage(stage, &identity);
    }
}

fn open_record(dir: &File, path: &Path) -> Option<File> {
    if !crate::uistore::try_lock_exclusive(dir).ok()? {
        return None;
    }
    let opened = OpenOptions::new().read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path);
    let locked = opened.ok().filter(|file| crate::uistore::try_lock_exclusive(file).unwrap_or(false));
    let _ = crate::uistore::unlock(dir);
    locked.filter(|file| file.metadata().is_ok_and(|meta| meta.is_file() && meta.nlink() != 0))
}

pub(crate) fn recover() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    let root = root()?;
    let scan = || -> io::Result<Option<PathBuf>> {
        let dir = match owner_dir(&root) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            result => result?,
        };
        let held = held_path(&dir);
        let mut recovered = None;
        for entry in fs::read_dir(&held)?.flatten() {
            if !entry.file_name().as_bytes().starts_with(PREFIX.as_bytes()) {
                continue;
            }
            let path = held.join(entry.file_name());
            let Some(file) = open_record(&dir, &path) else { continue };
            if let Some(claim) = Claim::decode(&file) {
                let staged = claim.staged.clone();
                match claim.restore() {
                    Ok(restored) => recovered = recovered.or(restored),
                    Err(error) => {
                        let error = from_io("undo", &staged.exact_text(), &error);
                        eprintln!("flea: copy undo recovery kept {}: {}", error.path, error.msg);
                        continue;
                    }
                }
            } else {
                clean_partial(&file);
            }
            let _ = fs::remove_file(path);
        }
        Ok(recovered)
    };
    scan().unwrap_or_else(|error| {
        eprintln!("flea: could not scan copy undo recovery at {}: {error}", root.display());
        None
    })
}
