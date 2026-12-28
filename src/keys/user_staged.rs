//! A staged copy of a file beside its target, under a name no other write uses, removed only while this write still owns it.
use std::fs;
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// A file as two looks at it compare: the same device and inode is the same file, whatever names it.
pub(super) type FileId = (u64, u64);

pub(super) fn file_id(meta: &fs::Metadata) -> FileId {
    #[cfg(unix)]
    {
        (meta.dev(), meta.ino())
    }
    #[cfg(not(unix))]
    {
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        (meta.len(), mtime)
    }
}

static NEXT: AtomicU64 = AtomicU64::new(0);

/// Two windows of one process once shared a pid-only temp name, and each unlinked the other's half-written file.
pub(crate) struct Temp {
    path: PathBuf,
    own: FileId,
    // Keep the staged inode pinned open while Temp lives so an unlink + create cannot reuse its (dev, ino).
    _pin: fs::File,
}

impl Temp {
    pub(crate) fn new(target: &Path, mode: u32, text: &str) -> Result<Self, String> {
        let said = |what: &str, path: &Path, error: std::io::Error| {
            format!(
                "{} could not be {what} ({:?})",
                path.display(),
                error.kind()
            )
        };
        let (target, pid) = (target.display(), std::process::id());
        for _ in 0..32 {
            let now = SystemTime::now().duration_since(UNIX_EPOCH);
            let nanos = now.map_or(0, |since| since.subsec_nanos());
            let serial = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = PathBuf::from(format!("{target}.{pid}.{serial}.{nanos}.tmp"));
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            options.mode(mode);
            #[cfg(not(unix))]
            let _ = mode;
            let mut file = match options.open(&path) {
                Ok(file) => file,
                // A name already taken is somebody else's file: it is never unlinked and never reused.
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(said("created", &path, error)),
            };
            let own = match file.metadata() {
                Ok(meta) => file_id(&meta),
                Err(error) => {
                    let _ = fs::remove_file(&path);
                    return Err(said("read", &path, error));
                }
            };
            // Synced before any rename, so a crash never publishes a name with no bytes behind it.
            let written = file
                .write_all(text.as_bytes())
                .and_then(|()| file.sync_all());
            let temp = Self {
                path,
                own,
                _pin: file,
            };
            written.map_err(|error| said("written", &temp.path, error))?;
            return Ok(temp);
        }
        Err(format!("{target} has no free temp name beside it"))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let named = fs::symlink_metadata(&self.path).map(|meta| file_id(&meta));
        if named.ok() == Some(self.own) {
            let _ = fs::remove_file(&self.path);
        }
    }
}
