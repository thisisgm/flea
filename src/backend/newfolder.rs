use super::menu_actions::Selected;
use super::opsreq::destdir::DestDir;
use super::opsname::name_refusal;
use super::undo::{ItemIdentity, Step};
use crate::error::{from_io, FleaError};
use flea::bytename::ExactText as _;
use std::path::{Path, PathBuf};

const NAME_TRIES: usize = 999;
const NEW_FOLDER: &str = "New Folder";

fn named(where_: &str, path: &Path, msg: &str) -> FleaError {
    FleaError {
        where_: where_.into(),
        path: path.to_string_lossy().into_owned(),
        msg: msg.into(),
    }
}

// Which folder one creation writes to: the parent's name, checked against the pair a request may give for it, or the
// folder its gate already holds open.
pub(super) enum Folder<'a> {
    Named(Option<(u64, u64)>),
    Held(&'a Path),
}

impl Folder<'_> {
    // Only a pair opens the name here; a gate's folder is never looked up by name again.
    fn open(&self, parent: &Path) -> Result<Option<DestDir>, &'static str> {
        match self {
            Self::Named(Some(shown)) => DestDir::open(Selected::opened(&parent.exact_text(), *shown)).map(Some),
            _ => Ok(None),
        }
    }

    fn at<'b>(&'b self, parent: &'b Path, opened: Option<&'b DestDir>) -> &'b Path {
        match self {
            Self::Named(_) => opened.map_or(parent, DestDir::at),
            Self::Held(at) => at,
        }
    }
}

// Explicit names remain exact; an empty name takes the first free default across all siblings.
#[cfg(test)]
pub fn mkdir(parent: &Path, name: &str) -> Result<(PathBuf, Vec<Step>), FleaError> {
    mkdir_in(parent, name, None, Folder::Named(None))
}

// Only automatic names use the supplied base; an explicit name always remains exact.
pub(super) fn mkdir_in(
    parent: &Path,
    name: &str,
    default_base: Option<&str>,
    folder: Folder<'_>,
) -> Result<(PathBuf, Vec<Step>), FleaError> {
    // Relative would resolve against the backend's own working directory, which no listing ever names.
    if !parent.is_absolute() {
        return Err(named("mkdir", parent, "a parent must be an absolute path"));
    }
    let base = if name.is_empty() {
        default_base.unwrap_or(NEW_FOLDER)
    } else {
        name
    };
    if let Some(refusal) = name_refusal(base) {
        return Err(named("mkdir", parent, refusal));
    }
    let changed = |why| named("mkdir", parent, why);
    let opened = folder.open(parent).map_err(changed)?;
    if let Some(refusal) = super::fsname::refuse_in(parent, base) {
        return Err(named("mkdir", parent, &refusal));
    }
    let at = folder.at(parent, opened.as_ref());
    let name = if name.is_empty() {
        match free_new_folder(at, base) {
            Some(d) => d,
            None => {
                return Err(named(
                    "mkdir",
                    parent,
                    "every default folder name here is already taken",
                ))
            }
        }
    } else {
        name.to_owned()
    };
    if let Some(opened) = &opened {
        opened.stands().map_err(changed)?;
    }
    // Written through the open folder, while the reply, the journal and every error keep the name that was asked for.
    let (dir, path) = (at.join(&name), parent.join(&name));
    match std::fs::create_dir(&dir) {
        Ok(()) => {
            let identity = ItemIdentity::inspect(&dir).map_err(|mut error| {
                error.path = path.exact_text().into_owned();
                error
            })?;
            Ok((path.clone(), vec![Step::MadeDir { path, identity }]))
        }
        // create_dir, never create_dir_all: a name already taken is a collision and must never merge.
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(named(
            "mkdir",
            &path,
            "a folder or file with that name already exists",
        )),
        Err(e) => Err(from_io("mkdir", &path.exact_text(), &e)),
    }
}

// The base and its suffixes skip every entry kind; exclusive creation still decides races.
fn free_new_folder(parent: &Path, base: &str) -> Option<String> {
    for n in 1..=NAME_TRIES {
        let name = if n <= 1 {
            base.to_string()
        } else {
            format!("{} {}", base, n)
        };
        if parent.join(&name).symlink_metadata().is_err() {
            return Some(name);
        }
    }
    None
}

// create_new performs collision refusal atomically, including a dangling symlink at the chosen name.
pub fn create_file(parent: &Path, name: &str) -> Result<(PathBuf, ItemIdentity), String> {
    create_file_in(parent, name, Folder::Named(None))
}

pub(super) fn create_file_in(parent: &Path, name: &str, folder: Folder<'_>) -> Result<(PathBuf, ItemIdentity), String> {
    if !parent.is_absolute() || !super::ops::valid_name(name) {
        return Err("New File requires an absolute folder and one non-empty filename.".into());
    }
    let path = parent.join(name);
    let opened = folder.open(parent)?;
    if let Some(opened) = &opened {
        opened.stands()?;
    }
    let target = folder.at(parent, opened.as_ref()).join(name);
    let file = std::fs::OpenOptions::new().write(true).create_new(true).open(target)
        .map_err(|e| format!("Could not create {}: {}.", path.display(), crate::error::io_message(&e)))?;
    let meta = file.metadata().map_err(|e| format!("Created {}, but undo cannot remove it: {}.", path.display(), crate::error::io_message(&e)))?;
    Ok((path, ItemIdentity::record(&meta)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testdir::TestDir;

    #[test]
    fn newfolder_racing_creates_never_share_or_overwrite_a_directory() {
        let d = TestDir::new("newfolder-race");
        let barrier = std::sync::Barrier::new(16);
        let results = std::thread::scope(|scope| {
            let jobs: Vec<_> = (0..16)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait();
                        mkdir_in(d.path(), "", Some("新建文件夹"), Folder::Named(None))
                    })
                })
                .collect();
            jobs.into_iter()
                .map(|job| job.join().unwrap())
                .collect::<Vec<_>>()
        });
        let mut made = std::collections::HashSet::new();
        for result in results {
            match result {
                Ok((path, steps)) => {
                    assert!(path.is_dir() && made.insert(path.clone()));
                    assert_eq!(
                        steps,
                        vec![Step::MadeDir {
                            path: path.clone(),
                            identity: ItemIdentity::inspect(&path).unwrap()
                        }]
                    );
                }
                Err(error) => {
                    assert_eq!(error.msg, "a folder or file with that name already exists")
                }
            }
        }
        assert!(!made.is_empty());
    }
}
