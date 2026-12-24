use super::{locale, paths::env_path, I18n, Paths};
use std::path::{Path, PathBuf};

impl I18n {
    /// On a standalone desktop, use the Flea preference before the system locale.
    pub fn load_for_current_session(paths: Paths) -> Self {
        let omarchy =
            env_path("HOME").is_some_and(|home| home.join(".local/state/omarchy").is_dir());
        let session = (!omarchy).then(|| {
            locale::SESSION_KEYS
                .iter()
                .filter_map(|key| Some(((*key).to_owned(), std::env::var(key).ok()?)))
                .collect()
        });
        let preference = crate::userfile::config_home().ok().map(preference_path);
        Self::load_for_session(paths, session, preference)
    }

    pub fn can_set_language(&self) -> bool {
        self.standalone && self.preference.is_some()
    }

    pub fn set_language(&self, code: &str) -> Result<(), String> {
        let path = self
            .preference
            .as_deref()
            .filter(|_| self.standalone)
            .ok_or("Flea's language preference is unavailable")?;
        if !self.roster.iter().any(|locale| locale.code == code) {
            return Err("Flea does not have that language".into());
        }
        let dir = path
            .parent()
            .ok_or("Flea's language preference has no directory")?;
        crate::uistore::make_dir(dir)?;
        let _lock = crate::uistore::take_lock(&path.with_extension("lock"))?;
        let target = language_write_target(path)?;
        crate::uistore::replace(&target, &format!("{code}\n"))
    }

    pub(super) fn language_path(&self) -> &Path {
        if self.standalone
            && let Some(path) = &self.preference {
                return path;
            }
        &self.paths.language_file
    }

    pub(super) fn session_language(&mut self) -> Option<String> {
        let values = self.session.as_ref().filter(|_| self.standalone)?;
        let get = |key: &str| {
            values
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.clone())
        };
        locale::pick_from_session(&mut self.roster, get)
    }

    pub(super) fn apply_saved_numeric(&mut self, session_code: &str) {
        if !self.standalone {
            // The roster only carries fallback grouping, so just the language in use asks glibc.
            super::format::set_grouping(&mut self.locale);
            return;
        }
        if self.locale.code == session_code {
            return;
        }
        super::format::set_grouping(&mut self.locale);
        let Some(values) = self.session.as_ref() else {
            return;
        };
        let get = |key: &str| {
            values
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.clone())
        };
        locale::apply_numeric(&mut self.locale, get);
    }
}

fn preference_path(config: PathBuf) -> PathBuf {
    config.join("flea/language")
}

fn language_write_target(path: &Path) -> Result<PathBuf, String> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_symlink() => {
            let target = std::fs::canonicalize(path).map_err(|error| {
                format!(
                    "could not resolve language preference {}: {error}",
                    path.display(),
                )
            })?;
            match std::fs::symlink_metadata(&target) {
                Ok(metadata) if metadata.is_file() => Ok(target),
                _ => Err(format!(
                    "language preference target {} is not a writable file",
                    target.display(),
                )),
            }
        }
        Ok(metadata) if metadata.is_file() => Ok(path.to_owned()),
        Ok(_) => Err(format!(
            "language preference {} is not a writable file",
            path.display(),
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(path.to_owned()),
        Err(error) => Err(format!(
            "could not inspect language preference {}: {error}",
            path.display(),
        )),
    }
}
