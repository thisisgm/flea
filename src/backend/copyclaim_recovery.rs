// A recovery record is locked before its item moves, and survives if the process dies while holding it.
use super::super::ItemIdentity;
use super::super::privatedir::{PrivateDir, exclusive, owner_only};
use crate::backend::copyfile::{held_path, open_dir};
use crate::backend::undocodec::{checked_path, decode_identity, identity, obj, s};
use crate::error::{FleaError, from_io};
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

struct Claim {
    source: PathBuf,
    staged: PathBuf,
    source_dir: ItemIdentity,
    staged_dir: ItemIdentity,
    item: ItemIdentity,
}

pub(super) struct Record {
    file: File,
    _dir: File,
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

impl Record {
    pub(super) fn prepare(
        private: &PrivateDir,
        expected: &ItemIdentity,
    ) -> io::Result<Option<Self>> {
        // Library tests own their filesystem fixtures and do not share the desktop's recovery directory.
        if cfg!(test) {
            return Ok(None);
        }
        let root = root().ok_or(ErrorKind::Unsupported)?;
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&root)?;
        let dir = owner_dir(&root)?;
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
            let path = held_path(&dir).join(&name);
            let file = match OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&path)
            {
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                result => result?,
            };
            let record = Self {
                path,
                file,
                _dir: dir,
                keep: false,
            };
            record.file.lock()?;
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
        file.take(65536).read_to_string(&mut text).ok()?;
        let doc = jsondoc::parse(&text).ok()?;
        Some(Self {
            source: checked_path(doc.get("source")?)?,
            staged: checked_path(doc.get("staged")?)?,
            source_dir: decode_identity(doc.get("source_dir")?)?,
            staged_dir: decode_identity(doc.get("staged_dir")?)?,
            item: decode_identity(doc.get("item")?)?,
        })
    }

    fn restore(self) -> Result<Option<PathBuf>, FleaError> {
        let Self {
            source: from,
            staged,
            source_dir,
            staged_dir,
            item,
            ..
        } = self;
        let restore = || -> io::Result<bool> {
            let from_dir = open_dir(from.parent().ok_or(ErrorKind::InvalidInput)?)?;
            let stage_at = staged.parent().ok_or(ErrorKind::InvalidInput)?;
            let stage_dir = match owner_dir(stage_at) {
                Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
                result => result?,
            };
            if !source_dir.same_item(&ItemIdentity::record(&from_dir.metadata()?))
                || !staged_dir.same_item(&ItemIdentity::record(&stage_dir.metadata()?))
            {
                return Err(io::Error::other("a recovery folder changed"));
            }
            let leaf = staged.file_name().ok_or(ErrorKind::InvalidInput)?;
            let at = held_path(&stage_dir).join(leaf);
            let restored = match at.symlink_metadata() {
                Ok(meta) => {
                    let current = ItemIdentity::record(&meta);
                    if !(item.unedited(&current) || item.is_dir() && item.same_item(&current)) {
                        return Err(io::Error::other("the claimed item changed"));
                    }
                    let public =
                        held_path(&from_dir).join(from.file_name().ok_or(ErrorKind::InvalidInput)?);
                    exclusive(&at, &public)?;
                    true
                }
                Err(e) if e.kind() == ErrorKind::NotFound => false,
                Err(e) => return Err(e),
            };
            let parent = owner_dir(stage_at.parent().ok_or(ErrorKind::InvalidInput)?)?;
            let name = stage_at.file_name().ok_or(ErrorKind::InvalidInput)?;
            let dir = held_path(&parent).join(name);
            if staged_dir.same_item(&ItemIdentity::record(&dir.symlink_metadata()?)) {
                fs::remove_dir(dir)?;
            }
            Ok(restored)
        };
        restore()
            .map(|restored| restored.then_some(from))
            .map_err(|e| from_io("undo", &staged.to_string_lossy(), &e))
    }
}

pub(crate) fn recover() -> Result<Option<PathBuf>, FleaError> {
    if cfg!(test) {
        return Ok(None);
    }
    let Some(root) = root() else { return Ok(None) };
    let dir = match owner_dir(&root) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        result => result.map_err(|e| from_io("undo", &root.to_string_lossy(), &e))?,
    };
    let held = held_path(&dir);
    let entries = fs::read_dir(&held).map_err(|e| from_io("undo", &root.to_string_lossy(), &e))?;
    let mut error = None;
    let mut recovered = None;
    for entry in entries.flatten() {
        if !entry.file_name().as_bytes().starts_with(PREFIX.as_bytes()) {
            continue;
        }
        let path = held.join(entry.file_name());
        let Ok(file) = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&path)
        else {
            continue;
        };
        if !crate::uistore::try_lock_exclusive(&file).unwrap_or(false)
            || !file
                .metadata()
                .is_ok_and(|meta| meta.is_file() && meta.nlink() != 0)
        {
            continue;
        }
        let Some(claim) = Claim::decode(&file) else {
            continue;
        };
        match claim.restore() {
            Ok(restored) => {
                recovered = recovered.or(restored);
                let _ = fs::remove_file(path);
            }
            Err(failed) => {
                error.get_or_insert(failed);
            }
        }
    }
    error.map_or(Ok(recovered), Err)
}
