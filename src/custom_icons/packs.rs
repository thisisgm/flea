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
const PACK: &str = "pack.toml";
const STARTER: &str = "name = \"Example Pack\"\nauthor = \"\"\n# theme = \"Papirus-Dark\"\n\
    \n[folders]\n# default = \"folder.svg\"\n# Projects = \"folder-code.svg\"\n\
    \n[extensions]\n# rs = \"rust.svg\"\n\n[mime]\n# \"video/*\" = \"video.svg\"\n";
const README: &str = "Add SVG, PNG or WebP files to example-pack, then uncomment or edit the entries in pack.toml.\nSelect the pack in Settings > Display > Icons.\n";

pub struct Pack {
    pub id: String,
    pub name: String,
    pub theme: Option<String>,
    pub root: PathBuf,
    folders: HashMap<String, String>,
    folded_folders: HashMap<String, String>,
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
        let folders = table(root, &doc, "folders").collect::<Vec<_>>();
        let mut folded_folders = HashMap::new();
        for (name, path) in &folders {
            if name != "default" {
                folded_folders
                    .entry(name.to_lowercase())
                    .or_insert_with(|| path.clone());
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
            folders: folders.into_iter().collect(),
            folded_folders,
            extensions,
            mimes: FileIcons::from_answers([&reply]).indexed(aliases),
        })
    }

    pub fn folder(&self, name: &str) -> Option<&str> {
        self.folders
            .get(name)
            .filter(|_| name != "default")
            .or_else(|| self.folded_folders.get(&name.to_lowercase()))
            .or_else(|| self.folders.get("default"))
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

fn entry_error(manifest: &Path, section: &str, key: &str, error: &str) {
    eprintln!(
        "Icon pack {} [{section}] {key}: {error}",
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
    let mut candidates = Vec::new();
    let mut entry_capped = false;
    for entry in entries.flatten() {
        if candidates.len() >= MAX_ENTRIES {
            entry_capped = true;
            break;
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
    if entry_capped {
        eprintln!(
            "Icon packs: {} exceeded {MAX_ENTRIES} candidate folders; skipping remaining entries",
            root.display()
        );
    }
    candidates.sort_unstable_by(|left, right| left.0.cmp(&right.0));
    let mut packs = Vec::new();
    for (id, path) in candidates {
        if packs.len() >= MAX_PACKS {
            eprintln!(
                "Icon packs: {} exceeded {MAX_PACKS} packs; ignoring remaining packs",
                root.display()
            );
            break;
        }
        if let Some(pack) = Pack::load(&path, id, aliases) {
            packs.push(pack);
        }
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
