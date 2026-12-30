// A recovery record is locked before its item moves, and survives if the process dies while holding it.
use super::super::ItemIdentity;
use super::super::privatedir::{exclusive, owner_only, place::keeps_names, PrivateDir};
use crate::backend::copyfile::{held_path, open_dir};
use crate::backend::undocodec::{checked_path, decode_identity, identity, obj, s};
use crate::jsondoc;
use flea::bytename::ExactText as _;
use std::fs::{self, DirBuilder, File, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};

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
            // An atomic hint lets recovery clean an empty stage even if the subsequent write is torn. A drive that keeps
            // no such attribute (NFSv3, some CIFS shares) still gets the record itself.
            match rustix::fs::fsetxattr(&record.file, STAGE_HINT, tip.as_bytes(), rustix::fs::XattrFlags::empty()) {
                Err(error) if !no_attributes(error) => return Err(error.into()),
                _ => {}
            }
            (&record.file).write_all(claim.encode().as_bytes())?;
            return Ok(Some(record));
        }
        Err(ErrorKind::AlreadyExists.into())
    }

    pub(super) fn keep(&mut self) {
        self.keep = true;
    }
}

// EOPNOTSUPP and ENOTSUP are one number on Linux.
fn no_attributes(error: rustix::io::Errno) -> bool {
    matches!(error, rustix::io::Errno::OPNOTSUPP | rustix::io::Errno::NOSYS)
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

    fn decode(bytes: &[u8]) -> Option<Self> {
        let doc = jsondoc::parse(std::str::from_utf8(bytes).ok()?).ok()?;
        Some(Self {
            source: checked_path(doc.get("source")?)?,
            staged: checked_path(doc.get("staged")?)?,
            source_dir: decode_identity(doc.get("source_dir")?)?,
            staged_dir: decode_identity(doc.get("staged_dir")?)?,
            item: decode_identity(doc.get("item")?)?,
        })
    }

    fn is_item(&self, there: &Metadata) -> bool {
        let there = ItemIdentity::record(there);
        self.item.unedited(&there) || self.item.is_dir() && self.item.same_item(&there)
    }

    fn source_folder(&self) -> io::Result<File> {
        let dir = open_dir(self.source.parent().ok_or(ErrorKind::InvalidInput)?)?;
        if !self.source_dir.same_item(&ItemIdentity::record(&dir.metadata()?)) {
            return Err(io::Error::other("a recovery folder changed"));
        }
        Ok(dir)
    }

    // The item that went back, or None when nothing was left to put back. An error keeps the record.
    fn restore(self, gate: &Gate) -> io::Result<Option<PathBuf>> {
        let stage_at = self.staged.parent().ok_or(ErrorKind::InvalidInput)?;
        let leaf = self.source.file_name().ok_or(ErrorKind::InvalidInput)?;
        let stage = match open_stage(stage_at, &self.staged_dir) {
            // A missing folder may have been moved with the item in it, so only the item back at its name settles this.
            Err(e) if e.kind() == ErrorKind::NotFound => {
                let folder = self.source_folder()?;
                let public = held_path(&folder).join(leaf);
                return match public.symlink_metadata() {
                    Ok(there) if self.is_item(&there) => gate.enter().map(|()| None),
                    _ => Err(io::Error::other("the private folder that holds the item is missing")),
                };
            }
            result => result?,
        };
        let at = held_path(&stage).join(self.staged.file_name().ok_or(ErrorKind::InvalidInput)?);
        let restored = match at.symlink_metadata() {
            Ok(there) if !self.is_item(&there) => return Err(io::Error::other("the claimed item changed")),
            Ok(_) => {
                let folder = self.source_folder()?;
                let public = held_path(&folder).join(leaf);
                gate.enter()?;
                exclusive(&at, &public)?;
                true
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {
                empty(&stage)?;
                gate.enter()?;
                false
            }
            Err(e) => return Err(e),
        };
        clean_stage(stage_at, &self.staged_dir);
        Ok(restored.then_some(self.source))
    }
}

// One decision shared by a worker and the request waiting for it: whichever comes first, the worker's first change or
// the end of the wait, shuts the other out. A mount that answers late therefore begins no change. A change already begun
// when the wait ends finishes on its own, and the worker then reports it itself.
#[derive(Default)]
struct Gate(AtomicU8);

impl Gate {
    const ENTERED: u8 = 1;
    const GIVEN_UP: u8 = 2;
    const LEFT: u8 = 3;
    const FINISHED: u8 = 4;

    fn enter(&self) -> io::Result<()> {
        self.0.compare_exchange(0, Self::ENTERED, Ordering::AcqRel, Ordering::Acquire).map(drop)
            .map_err(|_| ErrorKind::TimedOut.into())
    }

    // Ends the wait. Some(true) when the change had begun, None when the worker finished first and its answer is there.
    fn give_up(&self) -> Option<bool> {
        let ends = |now, then| self.0.compare_exchange(now, then, Ordering::AcqRel, Ordering::Acquire).is_ok();
        if ends(0, Self::GIVEN_UP) {
            return Some(false);
        }
        ends(Self::ENTERED, Self::LEFT).then_some(true)
    }

    // Whether the request still waits for the worker's answer.
    fn finish(&self) -> bool {
        !matches!(self.0.swap(Self::FINISHED, Ordering::AcqRel), Self::GIVEN_UP | Self::LEFT)
    }
}

fn open_stage(stage: &Path, expected: &ItemIdentity) -> io::Result<File> {
    let dir = owner_dir(stage)?;
    if !expected.same_item(&ItemIdentity::record(&dir.metadata()?)) {
        return Err(io::Error::other("a recovery folder changed"));
    }
    Ok(dir)
}

fn empty(stage: &File) -> io::Result<()> {
    match fs::read_dir(held_path(stage))?.next() {
        None => Ok(()),
        Some(Err(e)) => Err(e),
        Some(Ok(_)) => Err(io::Error::other("the private folder still holds an item")),
    }
}

fn clean_stage(stage: &Path, expected: &ItemIdentity) {
    let Some((parent, name)) = stage.parent().zip(stage.file_name()) else { return };
    if let Ok(parent) = open_dir(parent)
        && parent.metadata().is_ok_and(|meta| keeps_names(&meta))
    {
        let at = held_path(&parent).join(name);
        if at.symlink_metadata().is_ok_and(|meta| expected.same_item(&ItemIdentity::record(&meta))) {
            let _ = fs::remove_dir(at);
        }
    }
}

enum Saved {
    Whole(Claim),
    // The process died while it wrote the record, which is before the item moves. The hint names the folder made for it.
    Torn(PathBuf, ItemIdentity),
    // It died before the hint, too.
    Blank,
}

impl Saved {
    // An error is never read as a torn record, because the item may already be in the private folder.
    fn read(file: &File) -> io::Result<Self> {
        let mut bytes = Vec::new();
        file.take(MAX_RECORD).read_to_end(&mut bytes)?;
        if let Some(claim) = Claim::decode(&bytes) {
            return Ok(Self::Whole(claim));
        }
        let mut hint = Vec::with_capacity(8192);
        let (hint, _) = match rustix::fs::fgetxattr(file, STAGE_HINT, hint.spare_capacity_mut()) {
            Err(e) if bytes.is_empty() && (e == rustix::io::Errno::NODATA || no_attributes(e)) => return Ok(Self::Blank),
            result => result?,
        };
        let torn = || {
            let doc = jsondoc::parse(std::str::from_utf8(hint).ok()?).ok()?;
            let staged = checked_path(doc.get("staged")?)?;
            Some(Self::Torn(staged.parent()?.to_path_buf(), decode_identity(doc.get("staged_dir")?)?))
        };
        torn().ok_or_else(|| io::Error::other("the recovery record cannot be read"))
    }

    // A path on the mount this record needs, for the message and for skipping a mount that already went silent.
    fn at(&self) -> &Path {
        match self {
            Self::Whole(claim) => &claim.staged,
            Self::Torn(stage, _) => stage,
            Self::Blank => Path::new(""),
        }
    }

    fn settle(self, gate: &Gate) -> io::Result<Option<PathBuf>> {
        match self {
            Self::Whole(claim) => claim.restore(gate),
            Self::Torn(stage, identity) => {
                empty(&open_stage(&stage, &identity)?)?;
                gate.enter()?;
                clean_stage(&stage, &identity);
                Ok(None)
            }
            Self::Blank => gate.enter().map(|()| None),
        }
    }
}

// None is a record that is gone, one that another worker or process holds, or something that is no record. An error is one
// that is there and could not be opened.
fn open_record(dir: &File, path: &Path) -> io::Result<Option<File>> {
    if !crate::uistore::try_lock_exclusive(dir)? {
        return Ok(None);
    }
    let opened = OpenOptions::new().read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path);
    let locked = opened.and_then(|file| Ok(crate::uistore::try_lock_exclusive(&file)?.then_some(file)));
    let _ = crate::uistore::unlock(dir);
    let file = match locked {
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::WouldBlock) || e.raw_os_error() == Some(libc::ELOOP) => None,
        locked => locked?,
    };
    let Some(file) = file else { return Ok(None) };
    let meta = file.metadata()?;
    Ok((meta.is_file() && meta.nlink() != 0).then_some(file))
}

#[path = "copyclaim_scan.rs"]
mod scan;
pub(crate) use scan::{recover, Late, Recovered};
