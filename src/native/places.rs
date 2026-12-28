//! Folders to jump to: the home folders, zoxide's list and the ones opened lately.
use super::platform::{same_text, Os, Platform};
use super::wire::quoted;
use crate::jsondoc::{self, Json};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

const MAX_RECENT: usize = 24;
const MAX_ZOXIDE: usize = 30;

fn recent_path() -> Option<PathBuf> {
    Some(
        crate::userfile::config_home()
            .ok()?
            .join("flea")
            .join("recent.json"),
    )
}

fn recent() -> Vec<String> {
    let raw = recent_path()
        .and_then(|path| fs::read_to_string(path).ok())
        .unwrap_or_default();
    match jsondoc::parse(&raw) {
        Ok(Json::Arr(items)) => items
            .iter()
            .filter_map(Json::as_str)
            .map(String::from)
            .collect(),
        _ => Vec::new(),
    }
}

/// Moves `folder` to the front of the recent list on disk. Nothing is written when it is already there.
pub fn visited(folder: &str) {
    let Some(path) = recent_path().filter(|_| !folder.is_empty() && folder != "/") else {
        return;
    };
    let mut list = recent();
    if list.first().is_some_and(|first| same_text(first, folder)) {
        return;
    }
    list.retain(|known| !same_text(known, folder));
    list.insert(0, folder.to_string());
    list.truncate(MAX_RECENT);
    let _ = path.parent().map(fs::create_dir_all);
    let _ = fs::write(path, format!("[{}]", quoted(&list)));
}

fn favourites() -> Vec<String> {
    let Ok(home) = crate::userfile::home() else {
        return Vec::new();
    };
    let known = [
        "Desktop",
        "Documents",
        "Downloads",
        "Pictures",
        "Videos",
        "Movies",
        "Music",
    ];
    let known = known
        .iter()
        .map(|name| home.join(name))
        .filter(|path| path.is_dir());
    [home.clone()]
        .into_iter()
        .chain(known)
        .map(|path| Os::to_wire(&path))
        .collect()
}

fn zoxide() -> Vec<String> {
    let listed = Os::find_program("zoxide")
        .and_then(|program| Os::quiet(program).args(["query", "-l"]).output().ok());
    let Some(listed) = listed.filter(|output| output.status.success()) else {
        return Vec::new();
    };
    let listed = String::from_utf8_lossy(&listed.stdout);
    let lines = listed
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    lines
        .take(MAX_ZOXIDE)
        .map(|line| Os::to_wire(Path::new(line)))
        .collect()
}

pub fn jump(id: u64) -> String {
    let started = Instant::now();
    let (favourites, zoxide, recent) = (quoted(favourites()), quoted(zoxide()), quoted(recent()));
    format!(
        r#"{{"t":"jumped","id":{id},"favourites":[{favourites}],"zoxide":[{zoxide}],"recent":[{recent}],"frecency":{{}},"ms":{:.3}}}"#,
        started.elapsed().as_secs_f64() * 1000.0
    )
}
