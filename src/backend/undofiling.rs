// How an entry joins the journal: behind any open reservation, then the shared file, or this session's own ring.
use super::{placeholder_op, Entry, Journal, Step, UndoToken, DEPTH};

impl Journal {
    // Drops every manifest whose nonce left the shared doc with its entry.
    pub(super) fn prune(&mut self) {
        // With no manifest held there is nothing to drop, so the shared doc is not read for it.
        if self.manifests.is_empty() {
            return;
        }
        let Some(shared) = self.shared.clone() else {
            return;
        };
        let Some(live) = crate::backend::undoshare::live_nonces(&shared) else {
            return;
        };
        self.manifests.retain(|nonce, _| live.contains(nonce));
    }

    pub fn push(&mut self, entry: Entry) {
        if let Some(queue) = self.deferred.as_mut() {
            queue.push(crate::backend::renamework::Publication::Push(entry));
            return;
        }
        if let Some(entry) = self.gate.hold(entry) {
            self.file(entry);
        }
    }

    // A trash batch reserves its place at the announce, so a write accepted in the settle window files after it.
    pub(crate) fn reserve(&mut self, id: usize) {
        if let Some(queue) = self.deferred.as_mut() {
            queue.push(crate::backend::renamework::Publication::Reserve(id));
            return;
        }
        self.gate.reserve(id);
    }

    // The batch's entry (empty when all failed) fills its place, and every ready entry now leading files in queue order.
    pub(crate) fn fill(&mut self, id: usize, entry: Entry) {
        if let Some(queue) = self.deferred.as_mut() {
            queue.push(crate::backend::renamework::Publication::Fill(id, entry));
            return;
        }
        if let Some(entry) = self.gate.fill(id, entry) {
            self.push(entry);
        }
        for ready in self.gate.flush() {
            self.file(ready);
        }
    }

    // A quit files what the gate still holds, so a write accepted in the settle window keeps its entry past the window.
    pub(crate) fn release_held(&mut self) {
        if let Some(queue) = self.deferred.as_mut() {
            queue.push(crate::backend::renamework::Publication::Release);
            return;
        }
        self.retry_pending();
        for ready in self.gate.release() {
            self.file(ready);
        }
    }

    // An operation that changed nothing records nothing, so undo never reports a no-op as work.
    pub(super) fn file(&mut self, entry: Entry) {
        self.file_inner(entry, false);
    }

    // undolist.rs's file_inner wraps this, for the lists an entry names.
    pub(super) fn file_entry(&mut self, entry: Entry, job: bool) {
        if entry.steps.is_empty() {
            return;
        }
        if self.has_pending() {
            self.pending.push(entry);
            return;
        }
        self.revision = self.revision.wrapping_add(1);
        self.recorded = None;
        let shared = match &self.shared {
            Some(shared) => shared.clone(),
            None => return self.keep(entry, job),
        };
        let mut filed = entry.clone();
        let mut nonces = Vec::new();
        for index in 0..filed.steps.len() {
            let handle = match &filed.steps[index] {
                Step::Copied {
                    manifest: Some(handle),
                    ..
                } if !handle.requires_records() => handle.clone(),
                _ => continue,
            };
            let nonce = self.next_nonce();
            let elsewhere = handle.elsewhere();
            self.manifests.insert(nonce, handle);
            nonces.push(nonce);
            if let Step::Copied {
                manifest,
                manifest_nonce,
                ..
            } = &mut filed.steps[index]
            {
                *manifest = Some(elsewhere);
                *manifest_nonce = Some(nonce);
            }
        }
        match crate::backend::undoshare::push_entry_generation(&shared, &filed) {
            Ok((crate::backend::undoshare::PushResult::Stored, generation)) => {
                if job {
                    self.recorded = generation.map(|generation| UndoToken {
                        generation: Some(generation),
                        entry: filed,
                        revision: self.revision,
                    });
                }
                self.prune();
                return;
            }
            Ok((crate::backend::undoshare::PushResult::TooBig, _)) => {
                self.forget(&nonces);
                // A small barrier keeps the entry's place in line; a refused one keeps the entry here.
                let barrier = Entry {
                    op: placeholder_op(&entry.op),
                    steps: vec![Step::Barrier],
                };
                match crate::backend::undoshare::push_entry(&shared, &barrier) {
                    Ok(crate::backend::undoshare::PushResult::Stored) => {
                        self.prune();
                        return;
                    }
                    Ok(crate::backend::undoshare::PushResult::TooBig) => return,
                    Err(()) if shared.contended() => {
                        self.pending.push(entry);
                        return;
                    }
                    Err(()) => self.shared = None,
                }
            }
            Err(()) if shared.contended() => {
                self.forget(&nonces);
                self.pending.push(entry);
                return;
            }
            Err(()) => {
                self.forget(&nonces);
                self.shared = None;
            }
        }
        self.keep(entry, job);
    }

    // With no shared file this session's own ring holds the entry.
    fn keep(&mut self, entry: Entry, job: bool) {
        self.redo.clear();
        for step in &entry.steps {
            if let Step::Moved { before, after, .. } = step {
                self.rebase(before, after);
            }
        }
        if job {
            self.recorded = Some(UndoToken {
                generation: None,
                entry: entry.clone(),
                revision: self.revision,
            });
        }
        self.entries.push(entry);
        if self.entries.len() > DEPTH {
            self.entries.remove(0);
        }
    }

    fn forget(&mut self, nonces: &[u64]) {
        for nonce in nonces {
            self.manifests.remove(nonce);
        }
    }
}
