// Safe trash for the shelf: the same freedesktop Trash the window uses, never a permanent delete.
// The pile reference goes with the file so the card and the Downloads section refresh cleanly.
use crate::backend::menu_actions::Selected;
use crate::backend::trash;
use crate::shelf::Shelf;
use crate::shelfidentity::{listed, LISTED};
use flea::bytename::{display, is_refused, name_text, path_text, text_path};
use std::collections::{HashMap, HashSet};
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

#[cfg(test)]
pub(crate) type StandIn = std::rc::Rc<dyn Fn(&[PathBuf]) -> (Vec<PathBuf>, usize, String)>;
#[cfg(test)]
thread_local! {
    pub(crate) static STAND_IN: std::cell::RefCell<Option<StandIn>> =
        std::cell::RefCell::new(None);
}

// A shelf row is always an absolute path. Refusing empty, relative, root, home and parent-bearing
// paths keeps a stray argument from asking the Trash to take something much larger than a row. One
// file named twice is trashed once, or the second name would read as a failure after the move.
pub fn validate_paths(paths: &[String]) -> Result<Vec<PathBuf>, String> {
    if paths.is_empty() {
        return Err("shelf trash takes at least one path".to_string());
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for path in paths {
        if path.is_empty() {
            return Err("an empty path cannot be moved to the Trash".to_string());
        }
        let shown = display(path);
        if is_refused(path) {
            return Err(format!("{} does not name a file", shown));
        }
        let target = text_path(path);
        if !target.is_absolute() {
            return Err(format!("{} is not an absolute path", shown));
        }
        if target.file_name().is_none() {
            return Err(format!("{} cannot be moved to the Trash", shown));
        }
        if path.split('/').any(|part| part == "." || part == "..")
            || target
                .components()
                .any(|part| matches!(part, Component::CurDir | Component::ParentDir))
        {
            return Err(format!("{} is not a clean absolute path", shown));
        }
        if home.as_deref() == Some(target.as_ref()) {
            return Err("the home folder cannot be moved to the Trash".to_string());
        }
        if seen.insert(target.to_path_buf()) {
            out.push(target.into_owned());
        }
    }
    Ok(out)
}

#[cfg(test)]
fn stand_in(paths: &[PathBuf]) -> Option<(Vec<PathBuf>, usize, String)> {
    STAND_IN.with(|slot| slot.borrow().clone().map(|run| run(paths)))
}

// Sample input: "--listed 66306:131:32768 /d/a none /d/b" answers both paths and the identity before each.
// The card always asks this way. A path on its own is a person's word for whatever is there now.
fn named(rest: &[String]) -> Result<(Vec<String>, Option<Vec<&str>>), String> {
    let Some(pairs) = rest.strip_prefix(&[LISTED.to_string()]) else {
        return Ok((rest.to_vec(), None));
    };
    if pairs.len() % 2 != 0 {
        return Err("shelf trash --listed takes an identity before each path".to_string());
    }
    let paths = pairs.iter().skip(1).step_by(2).cloned().collect();
    Ok((paths, Some(pairs.iter().step_by(2).map(String::as_str).collect())))
}

// The items the Trash must still find at these paths; a path the card had no identity for is not taken on trust.
fn expected(paths: &[PathBuf], names: &[String], tokens: &[&str]) -> Result<Vec<Selected>, String> {
    let mut said: HashMap<PathBuf, &str> = HashMap::new();
    for (name, token) in names.iter().zip(tokens) {
        said.entry(text_path(name).into_owned()).or_insert(token);
    }
    let item = |path: &PathBuf| said.get(path).and_then(|token| listed(path.clone(), token)).ok_or_else(|| replaced(path));
    paths.iter().map(item).collect()
}

fn replaced(path: &Path) -> String {
    let name = name_text(path.file_name().unwrap_or_default().as_bytes());
    format!("{} changed after the shelf listed it, so nothing was moved to the Trash", display(&name))
}

fn is_gone(path: &Path) -> bool {
    path.symlink_metadata().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

fn trash_paths(paths: &[PathBuf], expected: Option<&[Selected]>) -> (Vec<PathBuf>, usize, String) {
    #[cfg(test)]
    if let Some(result) = stand_in(paths) {
        return result;
    }
    match trash::trash_checked(paths, expected) {
        Ok((entries, failed, reason)) => (
            entries.into_iter().map(|entry| entry.original).collect(),
            failed,
            reason,
        ),
        // The only refusal there is: one of the items is not the one that was listed.
        Err(reason) => {
            let other = expected.into_iter().flatten().find(|item| item.current().is_err());
            (Vec::new(), paths.len(), other.map(|item| replaced(&item.path)).unwrap_or(reason))
        }
    }
}

pub fn trash_into(shelf: &Shelf, rest: &[String]) -> Result<usize, String> {
    let (asked, tokens) = named(rest)?;
    let mut paths = validate_paths(&asked)?;
    let mut gone = 0;
    let mut items = None;
    if let Some(tokens) = tokens {
        // A file that is gone cannot be taken for another, so it fails alone and the rest still go.
        let all = paths.len();
        paths.retain(|path| !is_gone(path));
        gone = all - paths.len();
        items = Some(expected(&paths, &asked, &tokens)?);
    }
    let (moved, mut failed, mut reason) = trash_paths(&paths, items.as_deref());
    failed += gone;
    if gone > 0 && reason.is_empty() {
        reason = "those items are already gone".to_string();
    }
    // The pile's own spelling goes too: a folder can sit there with a trailing slash.
    let mut names: Vec<String> = moved.iter().map(|path| path_text(path).into_owned()).collect();
    names.extend(asked.iter().filter(|text| moved.iter().any(|path| *path == text_path(text))).cloned());
    shelf.remove(&names)?;
    if failed > 0 {
        let why = if reason.is_empty() {
            "the items could not be moved to the Trash"
        } else {
            reason.as_str()
        };
        return Err(why.to_string());
    }
    Ok(moved.len())
}

pub fn run(rest: &[String]) -> Result<usize, String> {
    let shelf = Shelf::user()?;
    trash_into(&shelf, rest)
}

// flea shelf trash [--listed] <path>...: how many items moved, which is what the card then says.
pub fn command(rest: &[String]) -> i32 {
    match run(rest) {
        Ok(count) => {
            println!("{}", count);
            0
        }
        Err(error) => {
            eprintln!("flea: {}", error);
            2
        }
    }
}

#[cfg(test)]
#[path = "shelftrash_tests.rs"]
mod tests;
