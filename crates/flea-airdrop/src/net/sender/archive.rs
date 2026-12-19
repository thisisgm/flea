use std::ffi::CString;
use std::os::fd::{AsRawFd, FromRawFd, RawFd};

use super::*;

/// Builds the `/Ask` offer for `paths` and compresses their archive into a
/// temporary file, returning it rewound with its length.
pub fn prepare(paths: &[PathBuf], compressor: Compressor) -> io::Result<(Offer, File, u64)> {
    prepare_cancellable(paths, compressor, &AtomicBool::new(false))
}

pub(super) fn prepare_cancellable(
    paths: &[PathBuf],
    compressor: Compressor,
    cancelled: &AtomicBool,
) -> io::Result<(Offer, File, u64)> {
    use std::collections::BTreeSet;

    let mut names = BTreeSet::new();
    let mut items = Vec::new();
    for path in paths {
        check_cancelled(cancelled)?;
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| invalid(format!("{} has no UTF-8 file name", path.display())))?;
        let canonical = RelPath::file_name(name).map_err(|e| invalid(e.to_string()))?;
        if !names.insert(canonical.last().to_string()) {
            return Err(invalid(format!("two items are called {name}")));
        }
        // Rebuild the last component so a trailing slash cannot bypass O_NOFOLLOW.
        let source = path.parent().unwrap_or(Path::new("")).join(name);
        items.push((name.to_string(), source));
    }
    if items.is_empty() {
        return Err(invalid("nothing to send".into()));
    }

    let mut spool = tempfile::tempfile()?;
    let mut writer = ArchiveWriter {
        encoder: Encoder::new(compressor, Compression::fast()),
        out: io::BufWriter::new(&mut spool),
        ino: 1,
        total: 0,
        cancelled,
        limits: Default::default(),
    };
    let mut files = Vec::new();
    for (name, path) in &items {
        let kind = std::fs::symlink_metadata(path)?.file_type();
        if !kind.is_dir() && !kind.is_file() {
            return Err(invalid(format!(
                "{} isn't a file or directory",
                path.display()
            )));
        }
        let source = open_source(libc::AT_FDCWD, path, kind.is_dir())?;
        let meta = source.metadata()?;
        // UP-2a: the root entry first.
        if files.is_empty() {
            writer.entry(&dir_entry(".", mtime(&meta)), None)?;
        }
        let archive_name = format!("./{name}");
        let size = if kind.is_dir() {
            writer.tree(&source, path, &archive_name)?
        } else {
            writer.file(source, path, &archive_name, &meta)?
        };
        files.push(AskFile {
            name: name.clone(),
            file_type: sender::uti(name, kind.is_dir()).into(),
            size: Some(size),
            bom_path: format!("./{name}"),
            is_directory: kind.is_dir(),
        });
    }
    writer.finish()?;
    let len = spool.stream_position()?;
    spool.rewind()?;
    Ok((Offer::Files(files), spool, len))
}

fn invalid(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn mtime(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs())
}

/// The owner a Mac's archives carry; receivers ignore it.
const UID: u32 = 501;
const GID: u32 = 20;

/// UP-2: entries for an odc archive.
pub fn file_entry(name: &str, size: u64, ino: u32, mtime: u64) -> Entry {
    Entry {
        name: name.into(),
        mode: cpio::MODE_FILE | 0o644,
        size,
        nlink: 1,
        ino,
        uid: UID,
        gid: GID,
        mtime,
    }
}

pub fn dir_entry(name: &str, mtime: u64) -> Entry {
    Entry {
        name: name.into(),
        mode: cpio::MODE_DIR | 0o755,
        size: 0,
        nlink: 2,
        ino: 0,
        uid: UID,
        gid: GID,
        mtime,
    }
}

fn check_cancelled(cancelled: &AtomicBool) -> io::Result<()> {
    if cancelled.load(Ordering::Relaxed) {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "AirDrop was cancelled.",
        ));
    }
    Ok(())
}

struct ArchiveWriter<'a, W: Write> {
    encoder: Encoder,
    out: W,
    ino: u32,
    total: u64,
    cancelled: &'a AtomicBool,
    limits: crate::proto::archive::extract::Limits,
}

impl<W: Write> ArchiveWriter<'_, W> {
    pub(super) fn entry(&mut self, entry: &Entry, data: Option<&mut dyn Read>) -> io::Result<()> {
        check_cancelled(self.cancelled)?;
        self.total = self.total.saturating_add(entry.size);
        if self.ino > self.limits.max_entries || self.total > self.limits.max_total {
            return Err(invalid("AirDrop archive exceeds transfer limits.".into()));
        }
        let mut entry = entry.clone();
        entry.ino = self.ino;
        self.ino += 1;
        let header = self.encoder.write(&cpio::odc_header(&entry));
        self.out.write_all(&header)?;
        if let Some(data) = data {
            let mut left = entry.size;
            let mut buf = vec![0; 64 << 10];
            while left > 0 {
                check_cancelled(self.cancelled)?;
                let n = data.read(&mut buf[..(left as usize).min(64 << 10)])?;
                if n == 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "file shrank while sending",
                    ));
                }
                left -= n as u64;
                let compressed = self.encoder.write(&buf[..n]);
                self.out.write_all(&compressed)?;
            }
        }
        Ok(())
    }

    fn file(
        &mut self,
        mut file: File,
        path: &Path,
        name: &str,
        meta: &std::fs::Metadata,
    ) -> io::Result<u64> {
        if !meta.is_file() {
            return Err(invalid(format!("{path:?} isn't a regular file")));
        }
        if meta.len() > cpio::ODC_MAX_SIZE {
            return Err(invalid(format!("{path:?} is too large for an archive")));
        }
        self.entry(
            &file_entry(name, meta.len(), 0, mtime(meta)),
            Some(&mut file),
        )?;
        Ok(meta.len())
    }

    /// A directory and everything under it, in name order. Symlinks and
    /// special files are left out. Returns the total file size.
    fn tree(&mut self, dir: &File, path: &Path, name: &str) -> io::Result<u64> {
        self.entry(&dir_entry(name, mtime(&dir.metadata()?)), None)?;
        RelPath::parse(name).map_err(|error| invalid(error.to_string()))?;
        let fd = dir.as_raw_fd();
        // Enumerate the held directory. Every child open is relative to its fd.
        let mut children: Vec<_> = std::fs::read_dir(format!("/proc/self/fd/{fd}"))?
            .take(self.limits.max_entries as usize + 1)
            .collect::<Result<_, _>>()?;
        if children.len() > self.limits.max_entries as usize {
            return Err(invalid("AirDrop directory exceeds the entry limit.".into()));
        }
        children.sort_by_key(|c| c.file_name());
        let mut total = 0;
        for child in children {
            let kind = child.file_type()?;
            if !kind.is_dir() && !kind.is_file() {
                continue;
            }
            let child_name = child.file_name();
            let child_path = path.join(&child_name);
            let utf8 = child_name
                .to_str()
                .filter(|name| RelPath::file_name(name).is_ok())
                .ok_or_else(|| invalid(format!("unsupported AirDrop name: {child_path:?}")))?;
            let archive_name = format!("{name}/{utf8}");
            RelPath::parse(&archive_name).map_err(|error| invalid(error.to_string()))?;
            let source =
                open_source(fd, Path::new(&child_name), kind.is_dir()).map_err(|error| {
                    io::Error::new(error.kind(), format!("{child_path:?}: {error}"))
                })?;
            total += if kind.is_dir() {
                self.tree(&source, &child_path, &archive_name)?
            } else {
                if utf8.starts_with("._") {
                    return Err(invalid(format!(
                        "AirDrop receivers may discard this AppleDouble name: {child_path:?}"
                    )));
                }
                let meta = source.metadata()?;
                self.file(source, &child_path, &archive_name, &meta)?
            };
        }
        Ok(total)
    }

    pub(super) fn finish(mut self) -> io::Result<()> {
        let trailer = self.encoder.write(&cpio::odc_trailer());
        self.out.write_all(&trailer)?;
        self.out.write_all(&self.encoder.finish())?;
        self.out.flush()
    }
}

fn open_source(parent: RawFd, path: &Path, directory: bool) -> io::Result<File> {
    let name = CString::new(path.as_os_str().as_encoded_bytes())?;
    let kind = if directory {
        libc::O_DIRECTORY
    } else {
        libc::O_NONBLOCK
    };
    // SAFETY: name is NUL-terminated, and the caller holds parent open.
    let fd = unsafe {
        libc::openat(
            parent,
            name.as_ptr(),
            libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | kind,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: openat returned a fresh descriptor owned by this function.
    Ok(unsafe { File::from_raw_fd(fd) })
}

#[cfg(test)]
mod tests;
