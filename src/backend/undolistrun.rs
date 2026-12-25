// The run of plain copies at the end of an operation's steps, kept in a list once it is long.
use super::record::{List, Open, COUNT_AT, FRAMING};
use super::{guard, is_list, nonces, unpark, AT_LEAST, MAX_BYTES, PARKED};
use crate::backend::undo::Step;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

// Watches one operation's steps grow and keeps each long run of plain copies into `dest` in a list instead.
pub(crate) struct Run {
    history: Option<PathBuf>,
    dest: PathBuf,
    // The first step of the run at the end of the steps, and how many steps were looked at.
    start: usize,
    seen: usize,
    pub(super) open: Option<Open>,
    too_big: bool,
    pub(super) cap: u64,
}

impl Run {
    pub(crate) fn new(history: Option<PathBuf>, dest: &Path, at: usize) -> Run {
        Run {
            history,
            dest: dest.to_path_buf(),
            start: at,
            seen: at,
            open: None,
            too_big: false,
            cap: MAX_BYTES,
        }
    }

    fn plain(&self, step: &Step) -> bool {
        matches!(step, Step::Copied { to, manifest: None, manifest_nonce: None, merge: false, .. } if to.parent() == Some(&self.dest))
    }

    fn drop_steps(steps: &mut Vec<Step>) {
        unpark(&nonces(steps));
        for step in steps.iter() {
            if is_list(step)
                && let Step::Copied { from, .. } = step
            {
                let _ = std::fs::remove_file(from);
            }
        }
        steps.clear();
    }

    pub(crate) fn gather(&mut self, steps: &mut Vec<Step>) {
        if self.too_big {
            Self::drop_steps(steps);
        }
        if self.history.is_none() {
            return;
        }
        if let Some(last) = steps
            .iter()
            .skip(self.seen)
            .rposition(|step| !self.plain(step))
        {
            self.close(steps);
            self.start = self.seen + last + 1;
        }
        self.seen = steps.len();
        if self.seen > self.start && (self.open.is_some() || self.seen - self.start >= AT_LEAST) {
            self.write(steps);
        }
    }

    fn write(&mut self, steps: &mut Vec<Step>) {
        let opened = self.open.take().map(Ok).unwrap_or_else(|| {
            let from = if let Step::Copied { from, .. } = &steps[self.start] {
                from.parent()
            } else {
                None
            };
            let open = Open::create(
                self.history.as_deref().unwrap_or(Path::new("")),
                from.unwrap_or(Path::new("/")),
            )?;
            let step = open
                .step(&self.dest)
                .map_err(|e| e.to_string())
                .inspect_err(|_| open.discard())?;
            steps.insert(self.start, step);
            self.start += 1;
            Ok::<_, String>(open)
        });
        let mut open = match opened {
            Ok(open) => open,
            Err(e) => return self.give_up(&e),
        };
        let records: Vec<Vec<u8>> = steps[self.start..]
            .iter()
            .map(|step| open.record(step))
            .collect();
        if records
            .iter()
            .map(|record| record.len() as u64 + FRAMING)
            .sum::<u64>()
            + open.manifest.len()
            > self.cap
        {
            open.discard();
            self.too_big = true;
            Self::drop_steps(steps);
            return self.give_up("it grew too large");
        }
        if let Err(e) = open.append(&records) {
            self.take_back(&open, steps);
            return self.give_up(&e);
        }
        open.count += records.len() as u64;
        steps.truncate(self.start);
        self.seen = self.start;
        self.open = Some(open);
    }

    // A list that cannot grow gives its files back as steps, which the history then judges by size as before.
    fn take_back(&mut self, open: &Open, steps: &mut Vec<Step>) {
        let read = open.step(&self.dest).ok().and_then(|step| {
            let mut list = List::open(&step).ok()?;
            let mut back = Vec::new();
            // A full disk can leave part of one more record behind the last whole one.
            while (back.len() as u64) < open.count {
                back.push(list.next().ok()??);
            }
            Some(back)
        });
        open.discard();
        match read {
            Some(back) => drop(steps.splice(self.start - 1..self.start, back)),
            None => {
                self.too_big = true;
                Self::drop_steps(steps);
            }
        }
    }

    fn give_up(&mut self, why: &str) {
        crate::backend::trashmanifest::log(&format!(
            "the undo list of a copy could not be kept: {why}"
        ));
        self.history = None;
    }

    // The finished list's step, its lock parked until a history names it.
    fn close(&mut self, steps: &mut Vec<Step>) {
        let Some(open) = self.open.take() else { return };
        let counted = open
            .manifest
            .file()
            .write_all_at(&open.count.to_le_bytes(), COUNT_AT);
        match counted.and_then(|()| open.step(&self.dest)) {
            Ok(step) => {
                steps[self.start - 1] = step;
                guard(&PARKED).push((open.nonce, open.held));
            }
            Err(e) => {
                self.take_back(&open, steps);
                self.give_up(&e.to_string());
            }
        }
    }

    pub(crate) fn finish(mut self, steps: &mut Vec<Step>) {
        self.gather(steps);
        self.close(steps);
        if self.too_big {
            Self::drop_steps(steps);
            *steps = vec![Step::Barrier];
        }
    }
}
