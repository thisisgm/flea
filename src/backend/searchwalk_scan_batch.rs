use super::{
    directory::read_classed,
    prep::{DirHint, LocalQueued},
    rel_of, Class, Index, Mutex, Ordering, Path, WalkProbes,
};
use crate::backend::{
    searchnames::Refusal,
    searchread::{read_file_into, Directory},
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
    hint: Option<DirHint>,
    watch_failed: bool,
    #[cfg(test)]
    serial: usize,
}

impl BatchReader<'_, '_> {
    pub(super) fn scan<T>(
        &self,
        pending: &mut Vec<LocalQueued>,
        dir_buf: &mut Directory,
        output: &mut T,
        mut on_dir: impl FnMut(
            &mut T,
            &Path,
            PathBuf,
            &Directory,
            Class,
            Option<DirHint>,
        ) -> Result<(), Refusal>,
        mut flush: impl FnMut(&mut T),
    ) -> Result<(), Refusal> {
        let mut local = Vec::with_capacity(pending.len());
        let mut remote = Vec::new();
        for queued in pending.drain(..) {
            if self.cancelled() {
                return Ok(());
            }
            if queued.dir != self.root && self.reader.skip_mount(&queued.dir) {
                continue;
            }
            if let Some(class) = self.reader.class(&queued.dir, queued.parent.as_ref()) {
                remote.push((queued.dir, class, queued.hint));
            } else { if let Some(dir) = self.open(queued.dir, queued.hint) {
                local.push(dir);
            }}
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
                return Ok(());
            }
            self.read_into(&dir, dir_buf);
            on_dir(output, &dir.dir, dir.rel, dir_buf, None, dir.hint)?;
        }
        if !remote.is_empty() {
            // Make even a short local batch visible before a remote read can block.
            flush(output);
        }
        for (dir, class, hint) in remote {
            if self.cancelled() {
                return Ok(());
            }
            let class = Some(class);
            if let Some((rel, directory)) = read_classed(
                self.index,
                self.root,
                &dir,
                &class,
                true,
                self.reader,
                self.probes,
            ) {
                on_dir(output, &dir, rel, &directory, class, hint)?;
                flush(output);
            }
        }
        Ok(())
    }

    fn cancelled(&self) -> bool {
        self.probes.cancel.load(Ordering::Relaxed)
    }

    fn open(&self, dir: PathBuf, hint: Option<DirHint>) -> Option<Opened> {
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
            hint,
            watch_failed: false,
            #[cfg(test)]
            serial,
        })
    }

    fn read_into(&self, dir: &Opened, out: &mut Directory) {
        #[cfg(test)]
        crate::backend::searchwalkhold::hold_walk_if_due(
            &self.probes.hold,
            dir.serial,
            &dir.dir,
            false,
        );
        read_file_into(
            &dir.file,
            false,
            self.reader.folder_links(),
            |_count| {
                #[cfg(test)]
                crate::backend::searchwalkhold::hold_read_if_due(
                    &self.probes.read_hold,
                    &dir.dir,
                    _count,
                );
            },
            || self.cancelled(),
            dir.watch_failed,
            out,
        );
        #[cfg(test)]
        crate::backend::searchwalkhold::hold_walk_if_due(
            &self.probes.hold,
            self.probes.opened.load(Ordering::Relaxed),
            &dir.dir,
            true,
        );
    }
}
