use super::{directory, valid_value};
use std::{
    collections::HashMap,
    fs::{self, OpenOptions},
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};
use toml_edit::Document;

const FILE: &str = "custom-icons.toml";
const LIMIT: u64 = 1024 * 1024;
pub type Overrides = HashMap<String, String>;

pub fn load_overrides(config: &Path) -> Result<Overrides, String> {
    load_text(&config.join(FILE))?.map_or_else(|| Ok(Overrides::new()), parse)
}

fn load_text(path: &Path) -> Result<Option<String>, String> {
    match crate::backend::regfile::read_text(path, LIMIT) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

fn parse(text: String) -> Result<Overrides, String> {
    let document = Document::parse(text).map_err(|error| error.to_string())?;
    let Some(paths) = document.get("paths") else {
        return Ok(Overrides::new());
    };
    let paths = paths.as_table_like().ok_or("Expected a [paths] table")?;
    Ok(paths
        .iter()
        .filter_map(|(path, item)| {
            let value = item.as_str().filter(|value| valid_value(value))?;
            Path::new(path)
                .is_absolute()
                .then(|| (path.to_owned(), value.to_owned()))
        })
        .collect())
}

pub fn save(
    config: &Path,
    key: &str,
    value: Option<&str>,
    write_directory: bool,
) -> Result<Overrides, String> {
    let path = crate::bytename::view(key);
    if !path.is_absolute() || value.is_some_and(|value| !valid_value(value)) {
        return Err("Invalid icon or item path".into());
    }
    fs::create_dir_all(config).map_err(|error| error.to_string())?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .custom_flags(crate::oflags::O_NOFOLLOW | crate::oflags::O_NONBLOCK)
        .open(config.join("custom-icons.lock"))
        .map_err(|error| error.to_string())?;
    if !lock.metadata().is_ok_and(|meta| meta.is_file())
        || !crate::uistore::try_lock_exclusive(&lock).map_err(|error| error.to_string())?
    {
        return Err("Icon settings are busy".into());
    }

    let file = config.join(FILE);
    let previous = load_text(&file)?;
    let mut paths = previous
        .as_ref()
        .map_or_else(|| Ok(Overrides::new()), |text| parse(text.clone()))?;
    let mut changed = false;
    if let Some(value) = value {
        if paths.get(key).is_none_or(|old| old != value) {
            paths.insert(key.to_owned(), value.to_owned());
            changed = true;
        }
    } else if paths.remove(key).is_some() {
        changed = true;
    }
    if changed {
        let mut entries: Vec<_> = paths.iter().collect();
        entries.sort_unstable_by_key(|(key, _)| *key);
        let mut text = String::from("[paths]\n");
        for (key, value) in entries {
            use std::fmt::Write as _;
            let quote = |value: &str| {
                crate::jsondoc::render_compact(&crate::jsondoc::Json::Str(value.to_owned()))
                    .replace('\x7f', "\\u007f")
            };
            let _ = writeln!(text, "{} = {}", quote(key), quote(value));
        }
        if text.len() as u64 > LIMIT {
            return Err("Icon settings exceed the file size limit".into());
        }
        atomic(&file, 0o600, &text).map_err(|error| error.to_string())?;
    }
    if write_directory {
        if let Err(error) = directory::edit(&path, value) {
            if changed {
                if let Some(previous) = previous {
                    atomic(&file, 0o600, &previous)
                } else {
                    fs::remove_file(&file)
                }
                .map_err(|rollback| {
                    format!("{error}; could not restore icon settings: {rollback}")
                })?;
            }
            return Err(error.to_string());
        }
    }
    Ok(paths)
}

pub(super) fn atomic(path: &Path, mode: u32, text: &str) -> io::Result<()> {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let id = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let temporary = path.with_file_name(format!(".flea-icon-{}-{id}.tmp", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(&temporary)?;
    let result = file
        .write_all(text.as_bytes())
        .and_then(|()| file.sync_all())
        .and_then(|()| fs::rename(&temporary, path));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testdir::TestDir;

    #[test]
    fn refusing_the_desktop_write_restores_previous_overrides() {
        let root = TestDir::new("custom-icon-rollback");
        let path = root.file("regular-file", "");
        let key = path.to_str().unwrap();
        save(root.path(), key, Some("folder"), false).unwrap();
        assert!(save(root.path(), key, Some("star"), true).is_err());
        assert_eq!(
            load_overrides(root.path())
                .unwrap()
                .get(key)
                .map(String::as_str),
            Some("folder")
        );
    }

    #[test]
    fn exact_paths_round_trip_and_reset_preserves_the_other_entry() {
        let root = TestDir::new("custom-icon-overrides");
        let one = "/read only/quotes\"and\\spaces";
        let two = "/symlink/to-file";
        assert!(load_overrides(root.path()).unwrap().is_empty());
        save(
            root.path(),
            one,
            Some("/home/user/Icon with spaces.svg"),
            false,
        )
        .unwrap();
        save(root.path(), two, Some("star"), false).unwrap();
        let map = load_overrides(root.path()).unwrap();
        assert_eq!(
            map.get(one).map(String::as_str),
            Some("/home/user/Icon with spaces.svg")
        );
        assert_eq!(map.get(two).map(String::as_str), Some("star"));
        assert_eq!(save(root.path(), one, None, false).unwrap().len(), 1);
        assert_eq!(
            load_overrides(root.path())
                .unwrap()
                .get(two)
                .map(String::as_str),
            Some("star")
        );
    }
}
