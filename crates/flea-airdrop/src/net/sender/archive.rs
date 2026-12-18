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
        items.push((name.to_string(), path.clone()));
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
    // UP-2a: the root entry first.
    writer.entry(
        &dir_entry(".", mtime(&std::fs::metadata(&items[0].1)?)),
        None,
    )?;
    let mut files = Vec::new();
    for (name, path) in &items {
        let meta = std::fs::symlink_metadata(path)?;
        let size = if meta.is_dir() {
            writer.tree(path, &format!("./{name}"))?
        } else if meta.is_file() {
            writer.file(path, &format!("./{name}"), &meta)?;
            meta.len()
        } else {
            return Err(invalid(format!(
                "{} isn't a file or directory",
                path.display()
            )));
        };
        files.push(AskFile {
            name: name.clone(),
            file_type: sender::uti(name, meta.is_dir()).into(),
            size: Some(size),
            bom_path: format!("./{name}"),
            is_directory: meta.is_dir(),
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

    pub(super) fn file(
        &mut self,
        path: &Path,
        name: &str,
        meta: &std::fs::Metadata,
    ) -> io::Result<()> {
        if meta.len() > cpio::ODC_MAX_SIZE {
            return Err(invalid(format!(
                "{} is too large for an archive",
                path.display()
            )));
        }
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt};

        let mut file = File::options()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)?;
        let opened = file.metadata()?;
        if !opened.is_file() || opened.ino() != meta.ino() || opened.dev() != meta.dev() {
            return Err(invalid(format!(
                "{} changed before sending",
                path.display()
            )));
        }
        self.entry(
            &file_entry(name, meta.len(), 0, mtime(meta)),
            Some(&mut file),
        )
    }

    /// A directory and everything under it, in name order. Symlinks and
    /// special files are left out. Returns the total file size.
    pub(super) fn tree(&mut self, path: &Path, name: &str) -> io::Result<u64> {
        self.entry(&dir_entry(name, mtime(&std::fs::metadata(path)?)), None)?;
        RelPath::parse(name).map_err(|error| invalid(error.to_string()))?;
        let mut children: Vec<_> = std::fs::read_dir(path)?
            .take(self.limits.max_entries as usize + 1)
            .collect::<Result<_, _>>()?;
        if children.len() > self.limits.max_entries as usize {
            return Err(invalid("AirDrop directory exceeds the entry limit.".into()));
        }
        children.sort_by_key(|c| c.file_name());
        let mut total = 0;
        for child in children {
            let Some(child_name) = child.file_name().to_str().map(String::from) else {
                continue;
            };
            if RelPath::file_name(&child_name).is_err() {
                continue;
            }
            let meta = std::fs::symlink_metadata(child.path())?;
            let child_path = format!("{name}/{child_name}");
            RelPath::parse(&child_path).map_err(|error| invalid(error.to_string()))?;
            if meta.is_dir() {
                total += self.tree(&child.path(), &child_path)?;
            } else if meta.is_file() {
                self.file(&child.path(), &child_path, &meta)?;
                total += meta.len();
            }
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
