use super::{
    confined_image, icon_name,
    pack_glob::{fold_glob, folder_pattern, matches_pattern},
};
use crate::{
    jsondoc::Json,
    mime_aliases::Aliases,
    ui_logic_plugin_settings::file_icons::{valid_mime_key, FileIcons, ResolvedFileIcons},
};
use std::{
    collections::HashMap,
    io::Read,
    path::{Path, PathBuf},
};
use toml_edit::Document;

const LIMIT: u64 = 64 * 1024;
const MAX_FOLDER_PATTERNS: usize = 64;
pub(super) const PACK: &str = "pack.toml";

pub struct Pack {
    pub id: String,
    pub name: String,
    pub theme: Option<String>,
    pub root: PathBuf,
    folder_default: Option<String>,
    folders: HashMap<String, String>,
    folded_folders: HashMap<String, String>,
    folder_patterns: Vec<(String, String)>,
    names: HashMap<String, String>,
    folded_names: HashMap<String, String>,
    extensions: HashMap<String, String>,
    mimes: ResolvedFileIcons,
}

impl Pack {
    pub(super) fn load(root: &Path, id: String, aliases: &Aliases) -> Option<Self> {
        let manifest = root.join(PACK);
        let (file, _) = super::open_pack_asset(root, &manifest)?;
        let mut text = String::new();
        if file.metadata().ok()?.len() > LIMIT
            || file.take(LIMIT + 1).read_to_string(&mut text).ok()? as u64 > LIMIT
        {
            return None;
        }
        let doc = Document::parse(text).ok()?;
        let name = doc.get("name")?.as_str()?.trim();
        if name.is_empty() || name.chars().any(char::is_control) {
            return None;
        }
        let theme = match doc.get("theme") {
            Some(theme) => Some(theme.as_str().filter(|value| icon_name(value))?.to_owned()),
            None => None,
        };
        let mut folder_default = None;
        let mut folders = HashMap::new();
        let mut folded_folders = HashMap::new();
        let mut folder_patterns = Vec::new();
        for (key, path) in table(root, &doc, "folders") {
            if !valid_name_key(&key) {
                entry_error(&manifest, "folders", &key, "invalid folder name");
            } else if key == "default" {
                folder_default = Some(path);
            } else if key.contains('*') {
                if folder_patterns.len() == MAX_FOLDER_PATTERNS {
                    entry_error(&manifest, "folders", &key, "too many folder patterns");
                } else if let Some(pattern) = folder_pattern(&key) {
                    folder_patterns.push((pattern, path));
                } else {
                    entry_error(&manifest, "folders", &key, "folder pattern is too long");
                }
            } else {
                insert_name(&mut folders, &mut folded_folders, key, path);
            }
        }
        let mut names = HashMap::new();
        let mut folded_names = HashMap::new();
        for (key, path) in table(root, &doc, "names") {
            if valid_name_key(&key) {
                insert_name(&mut names, &mut folded_names, key, path);
            } else {
                entry_error(&manifest, "names", &key, "invalid file name");
            }
        }
        let extensions = table(root, &doc, "extensions")
            .map(|(name, icon)| (name.to_ascii_lowercase(), icon))
            .collect();
        let mime = table(root, &doc, "mime")
            .filter_map(|(key, path)| {
                if !valid_mime_key(&key) {
                    entry_error(&manifest, "mime", &key, "invalid MIME key");
                    return None;
                }
                Some((key, Json::Str(path)))
            })
            .collect();
        let reply = Json::Obj(vec![
            ("op".into(), Json::Str("file-icons".into())),
            ("icons".into(), Json::Obj(mime)),
        ]);
        Some(Self {
            id,
            name: name.to_owned(),
            theme,
            root: root.to_owned(),
            folder_default,
            folders,
            folded_folders,
            folder_patterns,
            names,
            folded_names,
            extensions,
            mimes: FileIcons::from_answers([&reply]).indexed(aliases),
        })
    }

    pub fn folder(&self, name: &str) -> Option<&str> {
        if let Some(path) = self.folders.get(name) {
            return Some(path);
        }
        let mut folded = String::new();
        if !self.folded_folders.is_empty() {
            folded = name.to_lowercase();
            if let Some(path) = self.folded_folders.get(&folded) {
                return Some(path);
            }
        }
        if !self.folder_patterns.is_empty() {
            if self.folded_folders.is_empty() || !name.is_ascii() {
                fold_glob(name, &mut folded);
            }
            if let Some((_, path)) = self
                .folder_patterns
                .iter()
                .find(|(pattern, _)| matches_pattern(pattern.as_bytes(), folded.as_bytes()))
            {
                return Some(path);
            }
        }
        self.folder_default.as_deref()
    }

    pub fn file_name(&self, name: &str) -> Option<&str> {
        self.names
            .get(name)
            .or_else(|| {
                if self.folded_names.is_empty() {
                    return None;
                }
                self.folded_names.get(&name.to_lowercase())
            })
            .map(String::as_str)
    }

    pub fn extension(&self, name: &str) -> Option<&str> {
        let ext = Path::new(name).extension()?.to_str()?;
        self.extensions
            .get(&ext.to_ascii_lowercase())
            .map(String::as_str)
    }

    pub fn mime(&self, mime: &str, aliases: &Aliases) -> Option<&str> {
        self.mimes.resolve(mime, aliases)
    }
}

fn valid_name_key(key: &str) -> bool {
    !key.is_empty() && !key.chars().any(|ch| ch == '/' || ch.is_control())
}

fn insert_name(
    exact: &mut HashMap<String, String>,
    folded: &mut HashMap<String, String>,
    key: String,
    path: String,
) {
    folded
        .entry(key.to_lowercase())
        .or_insert_with(|| path.clone());
    exact.insert(key, path);
}

fn entry_error(manifest: &Path, section: &str, key: &str, error: &str) {
    eprintln!(
        "Icon pack {} [{section}] {key:?}: {error}",
        manifest.display()
    );
}

fn table<'a>(
    root: &'a Path,
    doc: &'a Document<String>,
    section: &'a str,
) -> impl Iterator<Item = (String, String)> + 'a {
    let manifest = root.join(PACK);
    let table = doc.get(section).and_then(|item| {
        item.as_table_like().or_else(|| {
            entry_error(&manifest, section, "", "expected a table");
            None
        })
    });
    table
        .into_iter()
        .flat_map(|table| table.iter())
        .filter_map(move |(key, value)| {
            let Some(asset) = value.as_str() else {
                entry_error(&manifest, section, key, "expected an image path");
                return None;
            };
            let icon = confined_image(root, Path::new(asset))
                .and_then(|path| path.into_os_string().into_string().ok());
            if icon.is_none() {
                entry_error(&manifest, section, key, &format!("unusable image: {asset}"));
            }
            icon.map(|icon| (key.to_owned(), icon))
        })
}

#[cfg(test)]
#[path = "packs_tests.rs"]
mod tests;
