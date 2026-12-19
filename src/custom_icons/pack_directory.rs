use super::{
    icon_name,
    packs::{Pack, PACK},
};
use crate::mime_aliases::Aliases;
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(super) const MAX_PACKS: usize = 64;
pub(super) const MAX_ENTRIES: usize = 256;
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
