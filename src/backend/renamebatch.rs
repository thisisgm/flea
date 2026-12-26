// One batch of renames in one folder: what the mount refused once is not asked again, and a server is asked side by side.
use super::{
    is_same_item_for_move, link_step, needs_gvfs_webdav_fallback, rename_exclusive, rename_path,
    rename_unflagged, BatchLinks, LinkSupport, Linked, RenameFail, EEXIST, EINVAL, EOPNOTSUPP, EXDEV,
};
use crate::backend::collide::names::fold_key;
use crate::backend::mountinfo::mount_type_in;
use crate::error::{from_io, FleaError};
use flea::bytename::ExactText as _;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const WORKERS: usize = 8;

// The refusals this batch has seen. It lives for one batch in one folder, so a refusal never reaches another mount.
#[derive(Default)]
pub(crate) struct RenameBatch {
    no_flag: AtomicBool,
    links: BatchLinks,
}

impl RenameBatch {
    // For the way back after a failure. Without an exclusive rename the old name stays as a second name of the file, so nothing is deleted that somebody else may have put there.
    pub(crate) fn keeping_old_names() -> Self {
        let mut batch = Self::default();
        batch.links.keep_old = true;
        batch
    }

    // After atomic() moved an item: it did so by a link, and the old name is still there.
    pub(crate) fn kept_old_name(&self) -> bool {
        self.links.keep_old && self.no_flag.load(Ordering::Relaxed)
    }

    // One rename with rename_path's checks and words; both names are in one folder. can_link: a file or a symlink.
    pub(crate) fn rename(&self, from: &Path, to: &Path, can_link: bool) -> Result<(), FleaError> {
        if self.atomic(from, to, can_link, true)? {
            return Ok(());
        }
        self.checked(from, to)
    }

    // The steps that refuse a taken name by themselves, so any number may run at once. false: only checked() can move this item. alone: nothing else of the batch runs, so a refusal may end hard links for the rest.
    pub(crate) fn atomic(&self, from: &Path, to: &Path, can_link: bool, alone: bool) -> Result<bool, FleaError> {
        if !self.no_flag.load(Ordering::Relaxed) {
            match rename_exclusive(from, to) {
                Ok(()) => return Ok(true),
                Err(e) if matches!(e.raw_os_error(), Some(EINVAL | EOPNOTSUPP)) => {
                    self.no_flag.store(true, Ordering::Relaxed)
                }
                // rename_path has its own ways for these: a copy, or a move through a temp name.
                Err(e)
                    if e.raw_os_error() == Some(EXDEV)
                        || needs_gvfs_webdav_fallback(from, &e)
                        || is_same_item_for_move(from, to) =>
                {
                    return Ok(false);
                }
                Err(e) => return Err(from_io("rename", &to.exact_text(), &e)),
            }
        }
        if !can_link || self.links.support() == LinkSupport::Unsupported {
            return Ok(false);
        }
        match link_step(from, to, Some(&self.links)) {
            Ok(Linked::Landed) => Ok(true),
            Ok(Linked::Refused) => {
                if alone {
                    self.links.ask_alone(to);
                }
                Ok(false)
            }
            Ok(Linked::NotThis) => Ok(false),
            Err(RenameFail::Hard(e) | RenameFail::CopyEligible(e)) => {
                if e.raw_os_error() == Some(EEXIST) && is_same_item_for_move(from, to) {
                    return Ok(false);
                }
                Err(from_io("rename", &to.exact_text(), &e))
            }
        }
    }

    // Looks at the new name, then renames in a way that would replace it, so only one may run at a time.
    fn checked(&self, from: &Path, to: &Path) -> Result<(), FleaError> {
        if !self.no_flag.load(Ordering::Relaxed) {
            return rename_path(from, to);
        }
        rename_unflagged(from, to)
    }

    // The first item alone learns what the mount refuses. Workers then take atomic steps only, and each file asks for its own link unless the first one learned that there are none. What is left goes one at a time after the last worker has ended.
    pub(crate) fn rename_together<I: Sync, T: Send>(
        &self,
        workers: usize,
        items: &[I],
        names: impl Fn(&I) -> (&PathBuf, &PathBuf, bool) + Sync,
        landed: impl Fn(&I) -> T + Sync,
    ) -> (Vec<T>, Option<FleaError>) {
        let queue: Vec<(usize, &I)> = items.iter().enumerate().collect();
        let (answers, mut error) = first_alone(workers, &queue, |(at, item)| {
            let (from, to, can_link) = names(item);
            let done = match at {
                0 => self.rename(from, to, can_link).map(|()| true)?,
                _ => self.atomic(from, to, can_link, false)?,
            };
            Ok((*at, *item, done.then(|| landed(item))))
        });
        let (mut done, mut left) = (Vec::with_capacity(items.len()), Vec::new());
        for (at, item, value) in answers {
            match value {
                Some(value) => done.push((at, value)),
                None => left.push((at, item)),
            }
        }
        for (at, item) in left {
            if error.is_some() {
                break;
            }
            let (from, to, _) = names(item);
            match self.checked(from, to) {
                Ok(()) => done.push((at, landed(item))),
                Err(e) => error = Some(e),
            }
        }
        done.sort_by_key(|(at, _)| *at);
        (done.into_iter().map(|(_, value)| value).collect(), error)
    }
}

// Whether every new name is apart from every other name of the batch on any server, so the order cannot matter. A name that is not UTF-8 has no known twin rule.
pub(crate) fn names_apart(old: &BTreeSet<PathBuf>, new: &BTreeSet<PathBuf>, items: usize) -> bool {
    let keys = |paths: &BTreeSet<PathBuf>| -> Option<BTreeSet<String>> {
        paths.iter().map(|path| leaf_key(path)).collect()
    };
    let (Some(old), Some(new)) = (keys(old), keys(new)) else {
        return false;
    };
    old.len() == items && new.len() == items && old.is_disjoint(&new)
}

// FAT and SMB servers drop dots and spaces at the end of a name.
fn leaf_key(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    Some(fold_key(name.trim_end_matches(['.', ' '])))
}

// NFS and sshfs answer several requests at a time; a desktop mount is slower that way, and a local disk needs no help.
pub(crate) fn workers_for(folder: &Path, items: usize) -> usize {
    if items < 2 {
        return 1;
    }
    let mounts = crate::backend::iomount::mountinfo().unwrap_or_default();
    match mount_type_in(folder, &mounts).as_deref() {
        Some("nfs" | "nfs4" | "fuse.sshfs") => WORKERS.min(items),
        _ => 1,
    }
}

// side_by_side after the first item has its answer, so a server that is silent from the start holds one thread, not all.
pub(crate) fn first_alone<I: Sync, T: Send, E: Send>(
    workers: usize,
    items: &[I],
    work: impl Fn(&I) -> Result<T, E> + Sync,
) -> (Vec<T>, Option<E>) {
    let Some((first, rest)) = items.split_first() else {
        return (Vec::new(), None);
    };
    let mut done = Vec::with_capacity(items.len());
    match work(first) {
        Ok(value) => done.push(value),
        Err(error) => return (done, Some(error)),
    }
    let (others, error) = side_by_side(workers, rest, work);
    done.extend(others);
    (done, error)
}

const STOP_BIT: usize = 1usize << (usize::BITS - 1);

fn claim(queue: &AtomicUsize, len: usize) -> Option<usize> {
    queue
        .try_update(Ordering::AcqRel, Ordering::Acquire, |at| {
            if at & STOP_BIT != 0 || at >= len {
                return None;
            }
            #[cfg(test)]
            tests::before_claim_update();
            Some(at + 1)
        })
        .ok()
}

fn stop(queue: &AtomicUsize) {
    queue.fetch_or(STOP_BIT, Ordering::AcqRel);
}

// Every answer in the order of the items, and the first error; after an error no worker takes another item.
pub(crate) fn side_by_side<I: Sync, T: Send, E: Send>(
    workers: usize,
    items: &[I],
    work: impl Fn(&I) -> Result<T, E> + Sync,
) -> (Vec<T>, Option<E>) {
    let queue = AtomicUsize::new(0);
    let run = || {
        let mut mine = Vec::new();
        while let Some(at) = claim(&queue, items.len()) {
            let answer = work(&items[at]);
            if answer.is_err() {
                stop(&queue);
            }
            mine.push((at, answer));
        }
        mine
    };
    #[cfg(test)]
    let server = fake::current();
    let helper = &|| {
        #[cfg(test)]
        fake::enter(server.clone());
        run()
    };
    // This thread is one of the workers, so the work ends even when the system refuses every other thread.
    let mut answers = std::thread::scope(|scope| {
        let helpers: Vec<_> = (1..workers.min(items.len()))
            .map_while(|_| thread().spawn_scoped(scope, helper).ok())
            .collect();
        let mut answers = run();
        for helper in helpers {
            answers.extend(helper.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)));
        }
        answers
    });
    answers.sort_by_key(|(at, _)| *at);
    let (mut done, mut error) = (Vec::with_capacity(answers.len()), None);
    for (_, answer) in answers {
        match answer {
            Ok(value) => done.push(value),
            Err(e) => error = error.or(Some(e)),
        }
    }
    (done, error)
}

fn thread() -> std::thread::Builder {
    let thread = std::thread::Builder::new().name("flea-rename".into());
    #[cfg(test)]
    let thread = fake::limit(thread);
    thread
}

#[cfg(test)]
#[path = "renamebatch_fake.rs"]
pub(crate) mod fake;
#[cfg(test)]
#[path = "renamebatch_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "renamebatch_support_tests.rs"]
mod support_tests;
