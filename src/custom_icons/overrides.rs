use super::{directory, valid_value};
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::Path,
    time::{Duration, Instant},
};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use toml_edit::{DocumentMut, Item, Table, Value};

const FILE: &str = "custom-icons.toml";
const LIMIT: u64 = 1024 * 1024;
const LOCK_WAIT: Duration = Duration::from_millis(250);
const LOCK_PAUSE: Duration = Duration::from_millis(5);
pub type Overrides = HashMap<String, String>;

pub fn load_overrides(config: &Path) -> Result<Overrides, String> {
    let file = config.join(FILE);
    load_text(&file)
        .and_then(|text| parse(text.as_deref()))
        .and_then(|doc| overrides(&doc))
        .inspect_err(|error| eprintln!("Custom icons: could not load {}: {error}", file.display()))
}

fn load_text(path: &Path) -> Result<Option<String>, String> {
    match crate::backend::regfile::read_text(path, LIMIT) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

fn parse(text: Option<&str>) -> Result<DocumentMut, String> {
    text.map_or_else(
        || Ok(DocumentMut::new()),
        |text| {
            text.parse()
                .map_err(|error: toml_edit::TomlError| error.to_string())
        },
    )
}

fn overrides(document: &DocumentMut) -> Result<Overrides, String> {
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

fn update(document: &mut DocumentMut, key: &str, value: Option<&str>) -> Result<bool, String> {
    if !document.contains_key("paths") {
        if value.is_none() {
            return Ok(false);
        }
        document.insert("paths", Item::Table(Table::new()));
    }
    let paths = document
        .get_mut("paths")
        .and_then(Item::as_table_like_mut)
        .ok_or("Expected a [paths] table")?;
    let Some(value) = value else {
        return Ok(paths.remove(key).is_some());
    };
    if let Some(item) = paths.get_mut(key) {
        if item.as_str() == Some(value) {
            return Ok(false);
        }
        let mut replacement = Value::from(value);
        if let Some(original) = item.as_value() {
            *replacement.decor_mut() = original.decor().clone();
        }
        *item = Item::Value(replacement);
    } else {
        paths.insert(key, Item::Value(Value::from(value)));
    }
    Ok(true)
}

struct Lock(File);

impl Drop for Lock {
    fn drop(&mut self) {
        // A sibling fork can still hold this open description until exec.
        let _ = self.0.unlock();
    }
}

fn lock(config: &Path) -> Result<Lock, String> {
    let mut opts = OpenOptions::new();
    opts.create(true).truncate(false).read(true).write(true);
    #[cfg(unix)]
    opts.mode(0o600)
        .custom_flags(crate::oflags::O_NOFOLLOW | crate::oflags::O_NONBLOCK);
    let file = opts
        .open(config.join("custom-icons.lock"))
        .map_err(|error| error.to_string())?;
    if !file.metadata().is_ok_and(|meta| meta.is_file()) {
        return Err("Icon settings lock is not a regular file".into());
    }
    let deadline = Instant::now() + LOCK_WAIT;
    loop {
        if crate::uistore::try_lock_exclusive(&file).map_err(|error| error.to_string())? {
            return Ok(Lock(file));
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err("Icon settings are busy".into());
        }
        std::thread::sleep(left.min(LOCK_PAUSE));
    }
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
    let _lock = lock(config)?;
    let file = config.join(FILE);
    let previous = load_text(&file)?;
    let mut document = parse(previous.as_deref())?;
    let changed = update(&mut document, key, value)?;
    let paths = overrides(&document)?;
    if changed {
        let text = document.to_string();
        if text.len() as u64 > LIMIT {
            return Err("Icon settings exceed the file size limit".into());
        }
        if previous.is_some() {
            crate::userfile::replace_file(&file, &text)?;
        } else {
            create(&file, &text).map_err(|error| format!("{}: {error}", file.display()))?;
        }
    }
    if write_directory
        && let Err(error) = directory::edit(&path, value) {
            let error = format!("{}: {error}", path.join(".directory").display());
            if changed {
                match previous {
                    Some(previous) => crate::userfile::replace_file(&file, &previous),
                    None => fs::remove_file(&file).map_err(|error| error.to_string()),
                }
                .map_err(|rollback| {
                    format!("{error}, could not restore icon settings: {rollback}")
                })?;
            }
            return Err(error);
        }
    Ok(paths)
}

fn create(path: &Path, text: &str) -> io::Result<()> {
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    opts.mode(0o600);
    let mut file = opts.open(path)?;
    let result = file
        .write_all(text.as_bytes())
        .and_then(|()| file.sync_all());
    if result.is_err() {
        let _ = fs::remove_file(path);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testdir::TestDir;

    #[test]
    fn saves_and_rollback_write_through_a_symlink() {
        let root = TestDir::new("custom-icon-symlink");
        let target = root.file("dotfiles.toml", "# keep\n[paths]\n");
        let link = root.join(FILE);
        std::os::unix::fs::symlink(&target, &link).unwrap();
        save(root.path(), "/test", Some("star"), false).unwrap();
        let saved = fs::read_to_string(&target).unwrap();
        assert!(saved.contains("\"/test\" = \"star\""));
        assert!(save(root.path(), "/test", Some("bookmark"), true).is_err());
        assert_eq!(fs::read_to_string(&target).unwrap(), saved);
        save(root.path(), "/test", None, false).unwrap();
        assert_eq!(fs::read_link(link).unwrap(), target);
        assert_eq!(fs::read_to_string(target).unwrap(), "# keep\n[paths]\n");
    }

    #[test]
    fn creating_settings_refuses_a_dangling_symlink() {
        let root = TestDir::new("custom-icon-dangling");
        let target = root.join("absent.toml");
        let link = root.join(FILE);
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(save(root.path(), "/test", Some("star"), false).is_err());
        assert_eq!(fs::read_link(link).unwrap(), target);
        assert!(!target.exists());
    }

    #[test]
    fn save_and_reset_preserve_unrelated_toml() {
        let root = TestDir::new("custom-icon-toml");
        let original = "# header\n[paths] # icons\nrelative = 3 # foreign\n\"/other\" = 'bookmark'\n\n[unrelated]\nflag = true\n";
        let path = root.file(FILE, original);
        save(root.path(), "/test", Some("star"), false).unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("relative = 3 # foreign\n\"/other\" = 'bookmark'"));
        assert!(saved.ends_with("\n[unrelated]\nflag = true\n"));
        save(root.path(), "/test", None, false).unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), original);
    }

    #[test]
    fn dropping_the_lock_releases_it_with_an_inherited_descriptor_open() {
        let root = TestDir::new("custom-icon-inherited-lock");
        let held = lock(root.path()).unwrap();
        let inherited = held.0.try_clone().unwrap();
        drop(held);
        assert!(lock(root.path()).is_ok());
        drop(inherited);
    }

    #[test]
    fn competing_saves_keep_both_changes() {
        let root = TestDir::new("custom-icon-competing");
        let held = lock(root.path()).unwrap();
        std::thread::scope(|scope| {
            let one = scope.spawn(|| save(root.path(), "/one", Some("star"), false));
            let two = scope.spawn(|| save(root.path(), "/two", Some("bookmark"), false));
            drop(held);
            one.join().unwrap().unwrap();
            two.join().unwrap().unwrap();
        });
        assert_eq!(load_overrides(root.path()).unwrap().len(), 2);
    }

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
    fn a_publication_conflict_rolls_back_the_staged_overrides() {
        use crate::custom_icons::directory_fd::{with_publication_hook, Exchange};

        let root = TestDir::new("custom-icon-publication-rollback");
        let folder = root.dir("folder");
        let dest = folder.join(".directory");
        let competing = root.file("competing", "[Desktop Entry]\nIcon=foreign\n");
        fs::write(&dest, "[Desktop Entry]\nIcon=before\n").unwrap();
        let key = folder.to_str().unwrap();
        save(root.path(), key, Some("folder"), false).unwrap();
        let settings = root.join(FILE);
        let original = fs::read_to_string(&settings).unwrap();
        let (target, staged_settings) = (dest.clone(), settings.clone());
        let error = with_publication_hook(
            move |phase| {
                if phase == Exchange::Before {
                    assert!(fs::read_to_string(&staged_settings)
                        .unwrap()
                        .contains("star"));
                    fs::rename(&competing, &target).unwrap();
                }
            },
            || save(root.path(), key, Some("star"), true),
        )
        .unwrap_err();
        assert!(error.contains(".directory changed"));
        assert_eq!(fs::read_to_string(settings).unwrap(), original);
        assert_eq!(
            fs::read_to_string(dest).unwrap(),
            "[Desktop Entry]\nIcon=foreign\n"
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
