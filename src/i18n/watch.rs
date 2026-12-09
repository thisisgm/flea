use super::I18n;
use std::path::{Path, PathBuf};

impl I18n {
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
