//! Copying and deleting whole trees. Every failure is reported against the item it belongs to: a move
//! may only delete a source whose copy is complete.
use super::platform::{path_key, DirEntry, EntryKind, Os, Platform};
use super::walk::{each, walk, Node, Visitor};
use std::io;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Failure details kept per run; the counts stay exact past it.
const KEPT_FAILURES: usize = 64;
/// Below this size, skip mid-file progress callbacks and batch per-thread accounting.
const PROGRESS_MIN_BYTES: u64 = 256 * 1024;
const BATCH_FILES: usize = 32;
const TICK_PACE: Duration = Duration::from_millis(50);

struct Batch<'a> {
    meter: &'a Meter,
    left: &'a [AtomicUsize],
    item: usize,
    done: usize,
    bytes: u64,
    last_tick: Instant,
}

impl Batch<'_> {
    fn flush(&mut self) {
        if self.bytes > 0 {
            self.meter.bytes.fetch_add(self.bytes, Ordering::Relaxed);
            self.bytes = 0;
        }
        if self.done > 0 {
            self.left[self.item].fetch_sub(self.done, Ordering::Relaxed);
            self.done = 0;
        }
    }
}

impl Drop for Batch<'_> {
    fn drop(&mut self) {
        self.flush();
    }
}

#[derive(Default)]
pub struct Meter {
    pub bytes: AtomicU64,
    pub cancel: AtomicBool,
}

impl Meter {
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

pub struct Failure {
    pub item: usize,
    pub path: PathBuf,
    pub error: String,
}

struct FileJob {
    item: usize,
    src: PathBuf,
    dst: PathBuf,
    size: u64,
    /// Some for a link, saying whether it names a directory.
    link: Option<bool>,
}

/// Everything a set of items needs copied, gathered first so one pool shares all of it.
#[derive(Default)]
pub struct Plan {
    files: Vec<FileJob>,
    failures: Vec<Failure>,
    pub bytes: u64,
}

struct Gather {
    item: usize,
    files: Vec<FileJob>,
    failures: Vec<Failure>,
}

impl Visitor<PathBuf> for Gather {
    fn entry(
        &mut self,
        parent: &Node<PathBuf>,
        entry: &DirEntry<'_>,
    ) -> ControlFlow<(), Option<PathBuf>> {
        let (src, dst) = (parent.path.join(entry.name), parent.carry.join(entry.name));
        if entry.kind == EntryKind::Dir {
            return ControlFlow::Continue(match make_dir(&dst) {
                Ok(()) => Some(dst),
                Err(error) => {
                    self.failures.push(Failure {
                        item: self.item,
                        path: src,
                        error: error.to_string(),
                    });
                    None
                }
            });
        }
        let link = (entry.kind != EntryKind::File).then_some(entry.kind == EntryKind::DirLink);
        self.files.push(FileJob {
            item: self.item,
            src,
            dst,
            size: entry.size,
            link,
        });
        ControlFlow::Continue(None)
    }

    fn unread(&mut self, node: &Node<PathBuf>, error: io::Error) {
        self.failures.push(Failure {
            item: self.item,
            path: node.path.clone(),
            error: error.to_string(),
        });
    }
}

fn make_dir(path: &Path) -> io::Result<()> {
    match std::fs::create_dir(path) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists && path.is_dir() => Ok(()),
        made => made,
    }
}

/// Whether `inner` is `outer` or lies under it.
pub fn within(inner: &Path, outer: &Path) -> bool {
    Path::new(&path_key(inner)).starts_with(path_key(outer))
}

impl Plan {
    pub fn add(&mut self, item: usize, src: &Path, dst: &Path, meter: &Meter) {
        if let Err(error) = self.gather(item, src, dst, meter) {
            self.failures.push(Failure {
                item,
                path: src.to_path_buf(),
                error: error.to_string(),
            });
        }
    }

    fn gather(&mut self, item: usize, src: &Path, dst: &Path, meter: &Meter) -> io::Result<()> {
        let kind = Os::kind(src)?;
        if path_key(src) == path_key(dst) {
            return Err(io::Error::other(
                "the source and the destination are the same",
            ));
        }
        if kind != EntryKind::Dir {
            let link = (kind != EntryKind::File).then_some(kind == EntryKind::DirLink);
            let size = if link.is_some() {
                0
            } else {
                std::fs::metadata(src)?.len()
            };
            self.bytes += size;
            self.files.push(FileJob {
                item,
                src: src.into(),
                dst: dst.into(),
                size,
                link,
            });
            return Ok(());
        }
        // Copying a folder into itself would chase its own copy forever.
        if within(dst, src) {
            return Err(io::Error::other("a folder cannot be copied into itself"));
        }
        std::fs::create_dir_all(dst)?;
        let root = vec![Node {
            path: src.to_path_buf(),
            carry: dst.to_path_buf(),
        }];
        for part in walk(root, &|| meter.cancelled(), || Gather {
            item,
            files: Vec::new(),
            failures: Vec::new(),
        }) {
            self.bytes += part.files.iter().map(|file| file.size).sum::<u64>();
            self.files.extend(part.files);
            self.failures.extend(part.failures);
        }
        Ok(())
    }

    /// Copies it all. Answers per item whether every part of it landed, and what did not.
    pub fn run(
        self,
        items: usize,
        meter: &Meter,
        tick: &(dyn Fn(&Path) + Sync),
    ) -> (Vec<bool>, Vec<Failure>) {
        let left: Vec<AtomicUsize> = (0..items).map(|_| AtomicUsize::new(0)).collect();
        for item in self
            .files
            .iter()
            .map(|file| file.item)
            .chain(self.failures.iter().map(|f| f.item))
        {
            left[item].fetch_add(1, Ordering::Relaxed);
        }
        let failures = Mutex::new(self.failures);
        each(
            &self.files,
            || Batch {
                meter,
                left: &left,
                item: 0,
                done: 0,
                bytes: 0,
                last_tick: Instant::now() - TICK_PACE,
            },
            |batch, file| {
                if meter.cancelled() {
                    return;
                }
                let small = file.link.is_some() || file.size < PROGRESS_MIN_BYTES;
                let seen = AtomicU64::new(0);
                let progress = |bytes: u64| {
                    meter.bytes.fetch_add(
                        bytes.saturating_sub(seen.swap(bytes, Ordering::Relaxed)),
                        Ordering::Relaxed,
                    );
                    tick(&file.src);
                    !meter.cancelled()
                };
                let copied = match file.link {
                    Some(to_dir) => Os::copy_link(&file.src, &file.dst, to_dir),
                    None if small => Os::copy_file(&file.src, &file.dst, None),
                    None => Os::copy_file(&file.src, &file.dst, Some(&progress)),
                };
                match copied {
                    Ok(()) if small => {
                        if batch.done > 0 && batch.item != file.item {
                            batch.flush();
                        }
                        batch.item = file.item;
                        batch.done += 1;
                        batch.bytes += file.size;
                        if batch.done >= BATCH_FILES || batch.bytes >= PROGRESS_MIN_BYTES {
                            batch.flush();
                        }
                        if batch.last_tick.elapsed() >= TICK_PACE {
                            batch.flush();
                            batch.last_tick = Instant::now();
                            tick(&file.src);
                        }
                    }
                    Ok(()) => {
                        progress(file.size.max(seen.load(Ordering::Relaxed)));
                        left[file.item].fetch_sub(1, Ordering::Relaxed);
                    }
                    Err(_) if meter.cancelled() => {}
                    Err(error) => {
                        let mut failures = failures.lock().unwrap_or_else(PoisonError::into_inner);
                        if failures.len() < KEPT_FAILURES {
                            failures.push(Failure {
                                item: file.item,
                                path: file.src.clone(),
                                error: error.to_string(),
                            });
                        }
                    }
                }
            },
        );
        // A cancelled gather may have missed files, so nothing it covers counts as whole.
        let whole = |left: &AtomicUsize| left.load(Ordering::Relaxed) == 0 && !meter.cancelled();
        (
            left.iter().map(whole).collect(),
            failures
                .into_inner()
                .unwrap_or_else(PoisonError::into_inner),
        )
    }
}

/// One tree, all or an error.
pub fn copy(src: &Path, dst: &Path) -> io::Result<()> {
    let meter = Meter::default();
    let mut plan = Plan::default();
    plan.add(0, src, dst, &meter);
    let (whole, failures) = plan.run(1, &meter, &|_| {});
    match failures.into_iter().next() {
        None if whole[0] => Ok(()),
        None => Err(io::Error::other("some items could not be copied")),
        Some(first) => Err(io::Error::other(format!(
            "{}: {}",
            first.path.display(),
            first.error
        ))),
    }
}

/// Whether a refused rename is one a copy can still carry out: another volume, or a folder onto a folder.
/// Anything else, such as a file in use, would fail again after leaving a second copy behind.
pub fn needs_copy(error: &io::Error, from: &Path, to: &Path) -> bool {
    error.kind() == io::ErrorKind::CrossesDevices
        || Os::volume_id(from) != Os::volume_id(to.parent().unwrap_or(to))
        || (to.is_dir() && Os::kind(from).is_ok_and(|kind| kind == EntryKind::Dir))
}

/// A rename, or across volumes a copy whose source goes only once all of it landed.
pub fn relocate(from: &Path, to: &Path) -> io::Result<()> {
    match std::fs::rename(from, to) {
        Ok(()) => return Ok(()),
        Err(error) if !needs_copy(&error, from, to) => return Err(error),
        Err(_) => {}
    }
    copy(from, to)?;
    match delete(&[from.to_path_buf()]).into_iter().next() {
        None => Ok(()),
        Some(failure) => Err(io::Error::other(failure.error)),
    }
}

#[path = "tree_delete.rs"]
mod remove;
pub use remove::{delete, failed_items};
