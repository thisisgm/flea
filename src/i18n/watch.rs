use super::{catalog, I18n};
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Stamp {
    device: u64,
    inode: u64,
    length: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

pub(super) fn stamp(path: &Path) -> Option<Stamp> {
    let m = std::fs::metadata(path).ok()?;
    #[cfg(unix)]
    {
        Some(Stamp {
            device: m.dev(),
            inode: m.ino(),
            length: m.len(),
            modified: (m.mtime(), m.mtime_nsec()),
            changed: (m.ctime(), m.ctime_nsec()),
        })
    }
    #[cfg(not(unix))]
    {
        let mod_dur = m
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .unwrap_or_default();
        let mt = (mod_dur.as_secs() as i64, mod_dur.subsec_nanos() as i64);
        Some(Stamp {
            device: 0,
            inode: 0,
            length: m.len(),
            modified: mt,
            changed: mt,
        })
    }
}

impl I18n {
    // Includes missing files, so creation, removal, replacement and same-length edits all trigger reload.
    pub fn poll_changed(&mut self) -> bool {
        match self.prepare_changed() {
            Some(prepared) => {
                *self = prepared;
                true
            }
            None => false,
        }
    }

    // Call on a worker: this checks metadata, including the identity of atomically replaced files.
    pub fn sources_unchanged(&self) -> bool {
        self.watched
            .iter()
            .all(|(path, before)| stamp(path) == *before)
            && self.language_unchanged()
    }

    /// The language file alone, for a caller that checks the catalogs less often.
    pub fn language_unchanged(&self) -> bool {
        catalog::read(self.language_path()) == self.language_text
    }

    // Stage a stable replacement without mutating the catalog any current frame still holds.
    pub fn prepare_changed(&self) -> Option<Self> {
        if self.sources_unchanged() {
            return None;
        }
        let mut prepared = Self::load_for_session(
            self.paths.clone(),
            self.session.clone(),
            self.preference.clone(),
        );
        prepared.paragraphs = self.paragraphs;
        prepared.sources_unchanged().then_some(prepared)
    }

    pub(super) fn watch(&mut self, path: PathBuf) -> PathBuf {
        self.watched.push((path.clone(), stamp(&path)));
        path
    }

    /// The source paths whose contents or metadata contribute to this snapshot.
    pub fn watched_paths(&self) -> impl Iterator<Item = &Path> {
        self.watched
            .iter()
            .map(|(path, _)| path.as_path())
            .filter(|path| !path.as_os_str().is_empty())
    }

    /// The folders holding the language file, registry and catalogs used by this snapshot.
    pub fn watched_dirs(&self) -> Vec<PathBuf> {
        let mut dirs: Vec<_> = self
            .watched_paths()
            .filter_map(|path| path.parent().map(Path::to_path_buf))
            .collect();
        if self.standalone {
            // The standalone roster also depends on directory contents, including unselected languages.
            dirs.extend(
                self.watched_paths()
                    .filter(|path| path.is_dir())
                    .map(Path::to_path_buf),
            );
        }
        dirs.sort();
        dirs.dedup();
        dirs
    }
}
