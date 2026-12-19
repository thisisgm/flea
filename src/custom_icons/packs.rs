use super::{confined_image, icon_name};
use crate::{
    jsondoc::Json,
    mime_aliases::Aliases,
    ui_logic_plugin_settings::file_icons::{valid_mime_key, FileIcons, ResolvedFileIcons},
};
use std::{
    collections::HashMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
};
use toml_edit::Document;

const LIMIT: u64 = 64 * 1024;
const MAX_PACKS: usize = 64;
const MAX_ENTRIES: usize = 256;
const MAX_FOLDER_PATTERNS: usize = 64;
const MAX_PATTERN_BYTES: usize = 128;
const PACK: &str = "pack.toml";
const STARTER: &str = r#"name = "Example Pack"
author = ""
# theme = "Papirus-Dark"

[folders]
# default = "folder.svg"
# Projects = "folder-code.svg"
# "agent-*" = "folder-robot.svg"

[names]
# LICENSE = "license.svg"
# ".gitignore" = "git.svg"

[extensions]
# rs = "rust.svg"

[mime]
# "video/*" = "video.svg"
"#;
const README: &str = "Add SVG, PNG or WebP files to example-pack, then uncomment or edit the entries in pack.toml.\nSelect the pack in Settings > Display > Icons.\n";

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
    fn load(root: &Path, id: String, aliases: &Aliases) -> Option<Self> {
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
        self.folders
            .get(name)
            .map(String::as_str)
            .or_else(|| {
                if self.folded_folders.is_empty() && self.folder_patterns.is_empty() {
                    return None;
                }
                let name = name.to_lowercase();
                self.folded_folders
                    .get(&name)
                    .or_else(|| {
                        self.folder_patterns
                            .iter()
                            .find(|(pattern, _)| {
                                matches_pattern(pattern.as_bytes(), name.as_bytes())
                            })
                            .map(|(_, path)| path)
                    })
                    .map(String::as_str)
            })
            .or(self.folder_default.as_deref())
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

fn folder_pattern(key: &str) -> Option<String> {
    if key.len() > MAX_PATTERN_BYTES {
        return None;
    }
    let mut pattern = key.to_lowercase();
    let mut previous_star = false;
    pattern.retain(|ch| {
        let repeated = ch == '*' && previous_star;
        previous_star = ch == '*';
        !repeated
    });
    (pattern.len() <= MAX_PATTERN_BYTES).then_some(pattern)
}

fn matches_pattern(pattern: &[u8], name: &[u8]) -> bool {
    let mut parts = pattern.split(|byte| *byte == b'*');
    let prefix = parts.next().unwrap_or_default();
    let Some(suffix) = parts.next_back() else {
        return name == prefix;
    };
    let Some(mut middle) = name
        .strip_prefix(prefix)
        .and_then(|name| name.strip_suffix(suffix))
    else {
        return false;
    };
    // The earliest end of each literal leaves the most room for later literals.
    let mut fallback = [0; MAX_PATTERN_BYTES];
    for part in parts {
        let Some(rest) = after_literal(middle, part, &mut fallback) else {
            return false;
        };
        middle = rest;
    }
    true
}

fn after_literal<'a>(
    name: &'a [u8],
    literal: &[u8],
    fallback: &mut [usize; MAX_PATTERN_BYTES],
) -> Option<&'a [u8]> {
    // KMP scans each literal and its share of the name in linear time with fixed stack storage.
    let mut matched = 0;
    for (index, &byte) in literal.iter().enumerate().skip(1) {
        while matched != 0 && literal[matched] != byte {
            matched = fallback[matched - 1];
        }
        matched += usize::from(literal[matched] == byte);
        fallback[index] = matched;
    }
    matched = 0;
    for (index, &byte) in name.iter().enumerate() {
        while matched != 0 && literal[matched] != byte {
            matched = fallback[matched - 1];
        }
        matched += usize::from(literal[matched] == byte);
        if matched == literal.len() {
            return Some(&name[index + 1..]);
        }
    }
    None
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

pub fn discover(config: &Path, aliases: &Aliases) -> Vec<Pack> {
    let Ok(root) = config.join("icons").canonicalize() else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(&root) else {
        return Vec::new();
    };
    let mut seen = 0usize;
    let mut candidates = Vec::new();
    for entry in entries.flatten() {
        seen += 1;
        if seen > MAX_ENTRIES {
            eprintln!(
                "Icon packs: {} exceeded {MAX_ENTRIES} entries; skipping pack discovery",
                root.display()
            );
            return Vec::new();
        }
        let Ok(id) = entry.file_name().into_string() else {
            continue;
        };
        let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if !icon_name(&id) || id == "system" || !is_dir {
            continue;
        }
        candidates.push((id, entry.path()));
    }
    candidates.sort_unstable_by(|left, right| left.0.cmp(&right.0));
    let mut packs = Vec::new();
    for (id, path) in candidates {
        let Some(pack) = Pack::load(&path, id, aliases) else {
            continue;
        };
        if packs.len() >= MAX_PACKS {
            eprintln!(
                "Icon packs: {} exceeded {MAX_PACKS} packs; ignoring remaining packs",
                root.display()
            );
            break;
        }
        packs.push(pack);
    }
    packs.sort_unstable_by(|left, right| {
        left.name
            .cmp(&right.name)
            .then_with(|| left.id.cmp(&right.id))
    });
    packs
}

pub fn open_packs(config: &Path) -> Result<PathBuf, String> {
    let icons = config.join("icons");
    create_packs(config, &icons).inspect_err(|error| {
        eprintln!(
            "Custom icons: could not open icons folder {}: {error}",
            icons.display()
        );
    })?;
    Ok(icons)
}

fn create_packs(config: &Path, icons: &Path) -> Result<(), String> {
    fs::create_dir_all(config).map_err(|error| error.to_string())?;
    match fs::create_dir(icons) {
        Ok(()) => {
            let example = icons.join("example-pack");
            fs::create_dir(&example).map_err(|error| error.to_string())?;
            crate::userfile::create_file(&example.join(PACK), STARTER)?;
            crate::userfile::create_file(&icons.join("README.txt"), README)?;
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists && icons.is_dir() => {}
        Err(error) => return Err(error.to_string()),
    }
    Ok(())
}

#[cfg(test)]
#[path = "packs_tests.rs"]
mod tests;
