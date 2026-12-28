use super::menu_actions::Selected;
use super::opsreq::destdir::{spelled, DestDir};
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

// Explicit names remain exact; an empty name takes the first free default across all siblings.
pub fn mkdir(parent: &Path, name: &str) -> Result<(PathBuf, Vec<Step>), FleaError> {
    mkdir_with_base(parent, name, None)
}

// Only automatic names use the supplied base; an explicit name always remains exact.
pub fn mkdir_with_base(
    parent: &Path,
    name: &str,
    default_base: Option<&str>,
) -> Result<(PathBuf, Vec<Step>), FleaError> {
    mkdir_in(parent, name, default_base, None)
}

pub(crate) fn mkdir_in(
    parent: &Path,
    name: &str,
    default_base: Option<&str>,
    expected: Option<(u64, u64)>,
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
    let held = expected
        .map(|id| DestDir::open(Selected::opened(&parent.exact_text(), id)))
        .transpose()
        .map_err(changed)?;
    if let Some(refusal) = super::fsname::refuse_in(parent, base) {
        return Err(named("mkdir", parent, &refusal));
    }
    let at = held.as_ref().map_or(parent, DestDir::at);
    let dir = if name.is_empty() {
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
        at.join(name)
    };
    if let Some(held) = &held {
        held.stands().map_err(changed)?;
    }
    let path = spelled(&dir).into_owned();
    match std::fs::create_dir(&dir) {
        Ok(()) => {
            let identity = ItemIdentity::inspect(&dir).map_err(|mut error| {
                if held.is_some() {
                    error.path = path.exact_text().into_owned();
                }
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
fn free_new_folder(parent: &Path, base: &str) -> Option<PathBuf> {
    for n in 1..=NAME_TRIES {
        let name = if n <= 1 {
            base.to_string()
        } else {
            format!("{} {}", base, n)
        };
        let candidate = parent.join(name);
        if candidate.symlink_metadata().is_err() {
            return Some(candidate);
        }
    }
    None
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
                        mkdir_with_base(d.path(), "", Some("新建文件夹"))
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
