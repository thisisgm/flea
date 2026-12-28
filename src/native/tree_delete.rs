//! Parallel permanent deletion for whole directory trees. Links go without what they name.
use super::super::platform::{DirEntry, EntryKind, Os, Platform};
use super::super::walk::{each, walk, Node, Visitor};
use super::Failure;
use std::io;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

#[derive(Default)]
struct Doomed {
    files: Vec<(usize, PathBuf)>,
    dirs: Vec<(usize, usize, PathBuf)>,
    failures: Vec<Failure>,
}

impl Visitor<(usize, usize)> for Doomed {
    fn entry(
        &mut self,
        parent: &Node<(usize, usize)>,
        entry: &DirEntry<'_>,
    ) -> ControlFlow<(), Option<(usize, usize)>> {
        let (item, depth) = parent.carry;
        let path = parent.path.join(entry.name);
        if entry.kind.is_dir() {
            self.dirs.push((depth + 1, item, path));
            return ControlFlow::Continue(Some((item, depth + 1)));
        }
        self.files.push((item, path));
        ControlFlow::Continue(None)
    }

    fn unread(&mut self, node: &Node<(usize, usize)>, error: io::Error) {
        self.failures.push(Failure {
            item: node.carry.0,
            path: node.path.clone(),
            error: error.to_string(),
        });
    }
}

/// Permanently removes each path. A link goes without what it names. Answers what is still there.
pub fn delete(paths: &[PathBuf]) -> Vec<Failure> {
    let mut all = Doomed::default();
    let mut roots = Vec::new();
    for (item, path) in paths.iter().enumerate() {
        match Os::kind(path) {
            Ok(EntryKind::Dir) => {
                all.dirs.push((0, item, path.clone()));
                roots.push(Node {
                    path: path.clone(),
                    carry: (item, 0),
                });
            }
            Ok(EntryKind::DirLink) => all.dirs.push((0, item, path.clone())),
            Ok(_) => all.files.push((item, path.clone())),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => all.failures.push(Failure {
                item,
                path: path.clone(),
                error: error.to_string(),
            }),
        }
    }
    if !roots.is_empty() {
        for part in walk(roots, &|| false, Doomed::default) {
            all.files.extend(part.files);
            all.dirs.extend(part.dirs);
            all.failures.extend(part.failures);
        }
    }
    let failures = Mutex::new(all.failures);
    let failed = |item: usize, path: &Path, removed: io::Result<()>| {
        if let Err(error) = removed
            && error.kind() != io::ErrorKind::NotFound
        {
            failures
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(Failure {
                    item,
                    path: path.to_path_buf(),
                    error: error.to_string(),
                });
        }
    };
    each(
        &all.files,
        || (),
        |(), (item, path)| failed(*item, path, Os::remove_file(path)),
    );
    // Deepest first, one level at a time: a directory is empty once the level below it is gone.
    all.dirs
        .sort_unstable_by_key(|dir| std::cmp::Reverse(dir.0));
    for level in all.dirs.chunk_by(|a, b| a.0 == b.0) {
        each(
            level,
            || (),
            |(), (_, item, path)| failed(*item, path, Os::remove_dir(path)),
        );
    }
    failures
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner)
}

/// How many of `count` items a failure list names.
pub fn failed_items(failures: &[Failure], count: usize) -> usize {
    let mut hit = vec![false; count];
    failures.iter().for_each(|failure| hit[failure.item] = true);
    hit.iter().filter(|&&hit| hit).count()
}
