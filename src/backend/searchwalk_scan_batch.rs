use super::{
    directory::{finish_scan, scan_classed, Scanned},
    rel_of, Index, Mutex, Ordering, Path, Queued, WalkProbes,
};
use crate::backend::{
    searchread::{read_file, ReadOptions},
    searchwalkread::Reader,
    searchwatch::Core,
};
use std::fs::File;
use std::path::PathBuf;
use std::sync::Arc;

pub(super) struct BatchReader<'a, 'mounts> {
    pub(super) index: &'a Mutex<Index>,
    pub(super) root: &'a Path,
    pub(super) hidden: bool,
    pub(super) reader: &'a Reader<'mounts>,
    pub(super) probes: &'a WalkProbes,
    pub(super) watch: Option<Arc<Core>>,
}

struct Opened {
    dir: PathBuf,
    rel: PathBuf,
    file: File,
    watch_failed: bool,
    #[cfg(test)]
    serial: usize,
}

impl BatchReader<'_, '_> {
    pub(super) fn scan<T>(
        &self,
        pending: &mut Vec<Queued>,
        output: &mut T,
        mut scanned: impl FnMut(&mut T, Scanned),
        mut flush: impl FnMut(&mut T),
    ) {
        let mut local = Vec::with_capacity(pending.len());
        let mut remote = Vec::new();
        for (dir, parent) in pending.drain(..) {
            if self.cancelled() {
                return;
            }
            if dir != self.root && self.reader.skip_mount(&dir) {
                continue;
            }
            if let Some(class) = self.reader.class(&dir, parent.as_ref()) {
                remote.push((dir, class));
            } else if let Some(dir) = self.open(dir) {
                local.push(dir);
            }
        }
        if let Some(watch) = &self.watch {
            // Arm every open descriptor before reading its directory so watch edits are replayed at landing.
            watch.arm_batch(
                local
                    .iter_mut()
                    .map(|dir| (dir.rel.as_path(), &mut dir.watch_failed)),
                &self.probes.cancel,
            );
        }
        for dir in local {
            if self.cancelled() {
                return;
            }
            scanned(output, self.read(dir));
        }
        if !remote.is_empty() {
            // Make even a short local batch visible before a remote read can block.
            flush(output);
        }
        for (dir, class) in remote {
            if self.cancelled() {
                return;
            }
            if let Some(read) = scan_classed(
                self.index,
                self.root,
                &dir,
                Some(class),
                self.hidden,
                true,
                self.reader,
                self.probes,
            ) {
                scanned(output, read);
                flush(output);
            }
        }
    }

    fn cancelled(&self) -> bool {
        self.probes.cancel.load(Ordering::Relaxed)
    }

    fn open(&self, dir: PathBuf) -> Option<Opened> {
        let serial = self.probes.opened.fetch_add(1, Ordering::Relaxed) + 1;
        #[cfg(not(test))]
        let _ = serial;
        let file = match self.reader.open_local(&dir, dir == self.root) {
            Ok(file) => file?,
            Err(error) => {
                if dir == self.root || !matches!(error.raw_os_error(), Some(2 | 20 | 40)) {
                    self.index.lock().unwrap().mark_partial("unreadable");
                }
                return None;
            }
        };
        Some(Opened {
            rel: rel_of(self.root, &dir),
            dir,
            file,
            watch_failed: false,
            #[cfg(test)]
            serial,
        })
    }

    fn read(&self, dir: Opened) -> Scanned {
        #[cfg(test)]
        crate::backend::searchwalkhold::hold_walk_if_due(
            &self.probes.hold,
            dir.serial,
            &dir.dir,
            false,
        );
        let read = read_file(
            &dir.file,
            false,
            |_count| {
                #[cfg(test)]
                crate::backend::searchwalkhold::hold_read_if_due(
                    &self.probes.read_hold,
                    &dir.dir,
                    _count,
                );
            },
            ReadOptions {
                follow: false,
                show_hidden: self.hidden,
            },
            || self.cancelled(),
            dir.watch_failed,
        );
        finish_scan(&dir.dir, dir.rel, read, self.hidden, None, self.probes)
    }
}
