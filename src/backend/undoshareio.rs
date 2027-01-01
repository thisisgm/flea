// Shared undo directory validation and atomic journal read/load/store helpers.
use super::{
    claims, diagnostic, Doc, StoredRedo, DIR_MODE, JOURNAL_FILE, LOCK_FILE, MAX_FILE_BYTES,
};
use crate::backend::manifestdir::current_uid;
use crate::backend::undorebase::RebaseMap;
use crate::backend::undostage::{read, Read, Staged};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub(crate) struct Shared {
    pub(super) dir: PathBuf,
    // Set when this handle's last lock attempt timed out behind another holder, so its caller retries instead of detaching.
    pub(super) contended: std::cell::Cell<bool>,
}

impl Shared {
    // FLEA_UNDO_DIR isolates one test run when set; otherwise the session dir under XDG_RUNTIME_DIR.
    pub(crate) fn from_env() -> Option<Shared> {
        if let Some(dir) = crate::userfile::env_dir("FLEA_UNDO_DIR") {
            return Self::at(dir);
        }
        let runtime = crate::userfile::env_dir("XDG_RUNTIME_DIR")?;
        Self::at(runtime.join("flea"))
    }

    // Tests take their directories as arguments, never a process-wide variable another test reads.
    pub(crate) fn at(dir: PathBuf) -> Option<Shared> {
        match validate_dir(&dir) {
            Ok(()) => Some(Shared {
                dir,
                contended: Default::default(),
            }),
            Err(msg) => {
                diagnostic(format_args!("{}", msg));
                None
            }
        }
    }

    pub(super) fn journal_path(&self) -> PathBuf {
        self.dir.join(JOURNAL_FILE)
    }

    pub(super) fn lock_path(&self) -> PathBuf {
        self.dir.join(LOCK_FILE)
    }

    pub(crate) fn contended(&self) -> bool {
        self.contended.get()
    }
}

// Created owner-only and re-read rather than trusted, so a planted symlink loses like manifestdir.
pub(super) fn validate_dir(dir: &Path) -> Result<(), String> {
    if dir.as_os_str().is_empty() {
        return Err(
            "the shared undo directory is empty, so undo stays in this process".to_string(),
        );
    }
    match dir.symlink_metadata() {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(DIR_MODE)
                .create(dir)
                .map_err(|e| {
                    format!(
                        "{} could not be created, so undo stays in this process ({:?})",
                        dir.display(),
                        e.kind()
                    )
                })?;
        }
        Err(e) => {
            return Err(format!(
                "{} could not be read, so undo stays in this process ({:?})",
                dir.display(),
                e.kind()
            ));
        }
    }
    let meta = dir.symlink_metadata().map_err(|e| {
        format!(
            "{} could not be re-read, so undo stays in this process ({:?})",
            dir.display(),
            e.kind()
        )
    })?;
    if meta.file_type().is_symlink() {
        return Err(format!(
            "{} is a symbolic link, so undo stays in this process",
            dir.display()
        ));
    }
    if !meta.is_dir() {
        return Err(format!(
            "{} is not a directory, so undo stays in this process",
            dir.display()
        ));
    }
    if meta.uid() != current_uid() {
        return Err(format!(
            "{} is not owned by this user, so undo stays in this process",
            dir.display()
        ));
    }
    if meta.permissions().mode() & 0o077 != 0 {
        return Err(format!(
            "{} is accessible to group or others, so undo stays in this process",
            dir.display()
        ));
    }
    Ok(())
}

fn empty_doc() -> Doc {
    Doc {
        undo: Vec::new(),
        redo: Vec::new(),
        push_gen: 0,
        job_gen: 0,
    }
}

// Reads and validates the journal file bytes; Ok(None) means no journal exists yet.
pub(super) fn read_text(
    shared: &Shared,
    count_read: bool,
) -> Result<Option<(std::fs::Metadata, String)>, ()> {
    let path = shared.journal_path();
    let meta = match path.symlink_metadata() {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            diagnostic(format_args!(
                "the shared undo journal could not be read ({:?}), so it was ignored",
                e.kind()
            ));
            return Err(());
        }
    };
    if meta.file_type().is_symlink() {
        diagnostic(format_args!(
            "the shared undo journal is a symbolic link, so it was ignored"
        ));
        return Err(());
    }
    if !meta.is_file() {
        diagnostic(format_args!(
            "the shared undo journal is not a regular file, so it was ignored"
        ));
        return Err(());
    }
    if meta.uid() != current_uid() {
        diagnostic(format_args!(
            "the shared undo journal is not owned by this user, so it was ignored"
        ));
        return Err(());
    }
    let file = match std::fs::File::open(&path) {
        Ok(file) => file,
        Err(e) => {
            diagnostic(format_args!(
                "the shared undo journal could not be read ({:?}), so it was ignored",
                e.kind()
            ));
            return Err(());
        }
    };
    let mut bytes = Vec::with_capacity(meta.len().min(MAX_FILE_BYTES) as usize + 1);
    use std::io::Read as _;
    if file
        .take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .is_err()
    {
        diagnostic(format_args!(
            "the shared undo journal could not be read, so it was ignored"
        ));
        return Err(());
    }
    if bytes.len() as u64 > MAX_FILE_BYTES {
        diagnostic(format_args!(
            "the shared undo journal is oversized, so it was ignored"
        ));
        return Err(());
    }
    #[cfg(test)]
    if count_read {
        crate::backend::undoprobe::read(bytes.len());
    }
    #[cfg(not(test))]
    let _ = count_read;
    match String::from_utf8(bytes) {
        Ok(text) => Ok(Some((meta, text))),
        Err(_) => {
            diagnostic(format_args!(
                "the shared undo journal is not valid UTF-8, so it was ignored"
            ));
            Err(())
        }
    }
}

// Applies `map` to an already-read journal text, using canonical scan first and full parse fallback on mismatch.
pub(super) fn load_text(
    shared: &Shared,
    raw: Option<(std::fs::Metadata, String)>,
    map: &mut RebaseMap,
) -> Result<Staged, ()> {
    let Some((meta, text)) = raw else {
        return Ok(Staged::new(&empty_doc()));
    };
    let mut staged = match Staged::over(text, map) {
        Ok(staged) => staged,
        Err(text) => match read(&text) {
            Read::Doc(mut doc) => {
                rebase_doc(&mut doc, map);
                Staged::new(&doc)
            }
            Read::Newer => return Err(()),
            Read::Malformed => {
                diagnostic(format_args!(
                    "the shared undo journal is malformed, so it was ignored"
                ));
                return Err(());
            }
        },
    };
    claims::load(&shared.dir, &meta, &mut staged);
    Ok(staged)
}

// One read and one pass, `map` applied; anything but a readable journal of our version is Err, so its writer keeps it.
pub(super) fn load(shared: &Shared, map: &mut RebaseMap) -> Result<Staged, ()> {
    load_text(shared, read_text(shared, true)?, map)
}

// Exclusive temp plus rename last, so a reader sees a complete file or none at all.
pub(super) fn store(shared: &Shared, staged: &Staged) -> Result<(), String> {
    let dest = shared.journal_path();
    let tmp = shared
        .dir
        .join(format!("{}.{}.tmp", JOURNAL_FILE, std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(crate::oflags::O_NOFOLLOW)
        .open(&tmp)
        .map_err(|e| {
            format!(
                "the shared undo journal could not be written ({:?})",
                e.kind()
            )
        })?;
    if staged.write_to(&mut file).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return Err("the undo history could not be saved".to_string());
    }
    std::fs::rename(&tmp, &dest)
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })
        .map_err(|e| {
            format!(
                "the shared undo journal could not be published ({:?})",
                e.kind()
            )
        })?;
    claims::store(&shared.dir, &file, staged);
    Ok(())
}

// One walk of the document for the whole batch of moves, however many there are.
fn rebase_doc(doc: &mut Doc, map: &mut RebaseMap) {
    if map.is_empty() {
        return;
    }
    if map.has_changes() {
        for entry in &mut doc.undo {
            entry.rebase_with(&mut |identity| map.moved(identity));
        }
    }
    if !map.skips_redo() {
        for stored in doc.redo.iter_mut().rev() {
            if let StoredRedo::Ok(replay) = stored
                && replay.rebase_redo(map).is_err()
            {
                break;
            }
        }
    }
}

// Trims by the sizes of the pieces; false when the newest record alone is over the cap.
pub(super) fn trimmed_to_fit(staged: &mut Staged) -> bool {
    staged.trim_to(MAX_FILE_BYTES);
    staged.fits(MAX_FILE_BYTES)
}
