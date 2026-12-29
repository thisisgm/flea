//! macOS native `~/.Trash` operations (move with collision-free naming, browse, empty).
use super::portable::{seconds, unsupported};
use crate::native::platform::TrashItem;
use std::io;
use std::path::PathBuf;

fn trash_dir() -> io::Result<PathBuf> {
    Ok(crate::userfile::home()
        .map_err(io::Error::other)?
        .join(".Trash"))
}

pub fn send(paths: &[PathBuf]) -> io::Result<()> {
    let dir = trash_dir()?;
    std::fs::create_dir_all(&dir)?;
    for path in paths {
        let name = path
            .file_name()
            .ok_or_else(unsupported)?
            .to_string_lossy()
            .into_owned();
        let target = (0usize..)
            .map(|n| {
                if n == 0 {
                    dir.join(&name)
                } else {
                    dir.join(format!("{name} {n}"))
                }
            })
            .find(|candidate| candidate.symlink_metadata().is_err())
            .unwrap_or_else(|| dir.join(&name));
        std::fs::rename(path, &target)?;
    }
    Ok(())
}

pub fn items() -> Vec<TrashItem> {
    let Ok(dir) = trash_dir() else {
        return Vec::new();
    };
    std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let data = entry.path();
            let meta = data.symlink_metadata().ok()?;
            let name = entry.file_name();
            if name == ".DS_Store" {
                return None;
            }
            Some(TrashItem {
                original: PathBuf::from(&name),
                deleted_unix: seconds(meta.modified().ok()?),
                size: if meta.is_dir() { 0 } else { meta.len() },
                directory: meta.is_dir(),
                info: None,
                data,
            })
        })
        .collect()
}

pub fn empty() -> io::Result<()> {
    let dir = trash_dir()?;
    for entry in std::fs::read_dir(&dir)?.flatten() {
        let path = entry.path();
        if path.is_dir() && !path.is_symlink() {
            std::fs::remove_dir_all(path)?;
        } else {
            std::fs::remove_file(path)?;
        }
    }
    Ok(())
}
