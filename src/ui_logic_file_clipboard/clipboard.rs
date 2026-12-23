//! The window's one file selection: what it published, what a watcher or foreign read reports, and which late reply may still land; a port of ui/js/Clipboard.js where dual panes share one session per backend id.
use super::paste::{PendingPaste, Showing};
use super::entry::{Beside, EntryHandle};
use super::owned::Owned;
use super::wire::{clip_get_line, clip_set_line};
use super::{words, Out, Said};
use crate::i18n::I18n;
use reports::View;
use spends::Spends;
use std::sync::Arc;

mod reports;
mod spends;

// The host's own reader, which watches beside the backends and takes no backend's id.
const HOST: u64 = u64::MAX;

// Sample input: { paths: [], moving: false, token: "" } is the empty selection.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Clip {
    pub paths: Vec<String>,
    pub moving: bool,
    pub token: String,
}

impl Clip {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }

    pub fn file_op(&self) -> &'static str {
        if self.moving {
            "cut"
        } else {
            "copy"
        }
    }
}

/// One unanswered publish, carrying its entry identity so a late token can reach live captures without stamping a newer selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetEntry {
    pub backend: u64,
    pub clip: Clip,
    entry: EntryHandle,
    // The generation this publish took, which orders it among the window's others.
    order: u64,
}

/// One unanswered fallback read, whose reply may still serve a waiting paste.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GetWait {
    pub backend: u64,
    pub generation: u64,
    pub sequence: u64,
    // Another backend answered a publish or a read meanwhile, so which of the two came last is unknown.
    crossed: bool,
    // The newest publish its own backend answered meanwhile; reads run beside writes, so only an answer that names it came after it.
    passed: String,
}

/// A paste held for a fallback read, with the destination it captured; it fires from whatever the selection is when the read answers, as ready does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PasteWait {
    pub backend: u64,
    pub pending: PendingPaste,
}

/// Whether a paste may run now or must wait for a fallback read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadOut {
    Now,
    Wait,
    Busy(Said),
}

#[derive(Default)]
pub struct Session {
    current: Arc<Clip>,
    beside: Beside,
    current_entry: EntryHandle,
    // The last entry the system clipboard refused; it matches the current one only while that one lives here alone.
    refused: EntryHandle,
    sets: Vec<SetEntry>,
    owned: Owned,
    spends: Spends,
    generation: u64,
    revision: u64,
    failed: Vec<u64>,
    gets: Vec<GetWait>,
    paste_waits: Vec<PasteWait>,
    // What each watcher said last since the anchor, the newest thing this window knows for itself: its last publish or read.
    views: Vec<View>,
    // The backend that made the anchor; None before there is one.
    anchor: Option<u64>,
    // The order of the publish that is the anchor; zero for any other.
    published: u64,
    // The order of the publish the current selection is or was, until another owner's is shown; zero for none.
    held: u64,
    // The current selection is not the anchor, or a publish from another backend may have landed after it.
    displaced: bool,
    get_sequence: u64,
    // The last read asked before the newest copy, or the last accepted one; no older read may land.
    settled_get_sequence: u64,
}

impl Session {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn current(&self) -> &Clip {
        &self.current
    }

    /// Holds this entry and its eventual token until the paste completes or is cancelled.
    pub fn capture(&self) -> EntryHandle {
        self.current_entry.clone()
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Moves whenever the selection's paths or cut intent change, including a fallback read's replacement, so a lookup keyed by it is never stale.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn watch_failed(&self, backend: u64) -> bool {
        self.failed.contains(&backend)
    }

    pub fn available(&self) -> bool {
        !self.current.is_empty()
    }

    /// What a paste does with the selection as it is now.
    pub fn plan(&self, i18n: &I18n, pending: &PendingPaste, showing: Showing<'_>) -> Vec<Out> {
        super::paste::plan(&self.current, self.image_available(), i18n, pending, showing)
    }

    pub fn image_available(&self) -> bool {
        self.beside == Beside::Image
    }

    /// Text without files or an image; it may name a path, which only the paste itself reads.
    pub fn text_available(&self) -> bool {
        self.beside == Beside::Text
    }

    /// Whether the files held are this window's own and never reached the system clipboard, so no offer can name them.
    pub fn held_alone(&self) -> bool {
        self.published != 0 && self.refused == self.current_entry
    }

    /// Whether a paste is answered from what is already known, with no read of the clipboard first. A publish that still is the selection vouches for itself while no watcher names another owner's; anything else needs a live watch and every watcher's word, which never vouches for a cut already spent.
    pub fn reads_now(&self, backend: u64) -> bool {
        let watched = !self.failed.contains(&backend);
        let own = self.publishing() || (watched && self.held_alone());
        (own && self.unrivalled())
            || (watched && self.settled() && !self.holds_spent())
    }

    fn publishing(&self) -> bool {
        self.sets.iter().any(|set| set.entry == self.current_entry)
    }

    pub fn pending_sets(&self) -> usize {
        self.sets.len()
    }

    pub fn pending_gets(&self) -> usize {
        self.gets.len()
    }

    /// Whether a paste on this backend still waits for its fallback read.
    pub fn paste_waiting(&self, backend: u64) -> bool {
        self.paste_waits.iter().any(|wait| wait.backend == backend)
    }

    /// A backend cannot answer after it ends; its replacement must read afresh.
    pub fn disconnected(&mut self, backend: u64) {
        if !self.failed.contains(&backend) {
            self.failed.push(backend);
        }
        let pending = self.sets.len();
        let lost = self
            .sets
            .iter()
            .any(|set| set.backend == backend && set.order == self.published);
        self.sets.retain(|entry| entry.backend != backend);
        self.gets.retain(|wait| wait.backend != backend);
        self.paste_waits.retain(|wait| wait.backend != backend);
        if self.sets.len() < pending {
            // Whether it reached the clipboard first is never answered.
            self.unsettle();
        }
        if lost {
            self.follow(false, false);
        }
    }

    fn take_set(&mut self, backend: u64) -> Option<SetEntry> {
        self.sets
            .iter()
            .position(|entry| entry.backend == backend)
            .map(|at| self.sets.remove(at))
    }

    fn take_get(&mut self, backend: u64) -> Option<GetWait> {
        self.gets
            .iter()
            .position(|wait| wait.backend == backend)
            .map(|at| self.gets.remove(at))
    }

    fn take_paste_wait(&mut self, backend: u64) -> Option<PasteWait> {
        self.paste_waits
            .iter()
            .position(|wait| wait.backend == backend)
            .map(|at| self.paste_waits.remove(at))
    }

    fn replace(clip: &str, paths: Vec<String>, token: String) -> Clip {
        match clip {
            "copy" | "cut" => Clip { moving: clip == "cut", paths, token },
            _ => Clip::empty(),
        }
    }

    // Sample input: copy ["/a/f1"] publishes clipSet and keeps the paths locally at once.
    pub fn set(&mut self, backend: u64, paths: Vec<String>, moving: bool) -> Vec<Out> {
        self.generation += 1;
        self.revision += 1;
        self.settled_get_sequence = self.get_sequence;
        self.views.clear();
        self.anchor = Some(backend);
        self.published = self.generation;
        self.held = self.generation;
        self.displaced = false;
        let clip = Clip { paths, moving, token: String::new() };
        let line = clip_set_line(clip.file_op(), &clip.paths);
        self.current = Arc::new(clip.clone());
        self.beside = Beside::Nothing;
        self.current_entry = EntryHandle::default();
        self.sets.push(SetEntry {
            backend,
            clip,
            entry: self.current_entry.clone(),
            order: self.generation,
        });
        vec![Out::Send(line)]
    }

    // An answered set stamps its shared entry, but can publish only while that entry remains current.
    pub fn on_set(
        &mut self,
        i18n: &I18n,
        backend: u64,
        ok: bool,
        token: &str,
        error: &str,
    ) -> (Vec<Out>, Option<Clip>) {
        let Some(entry) = self.take_set(backend) else {
            return (Vec::new(), None);
        };
        let mut out = Vec::new();
        let mut publish = None;
        if !ok {
            self.refused = entry.entry.clone();
            out.push(Out::Say(Said { text: words::set_failed(i18n, error), error: true, paste_hint: false }));
        } else {
            entry.entry.stamp(token);
            self.owned.answered(token, entry.order);
            if self.current_entry == entry.entry {
                Arc::make_mut(&mut self.current).token = token.to_string();
                publish = Some(self.current().clone());
            }
        }
        self.answered(&entry, if ok { token } else { "" });
        (out, publish)
    }

    // Sample input: an errored watch fails the backend but keeps the local copy.
    pub fn on_changed(
        &mut self,
        backend: u64,
        clip: &str,
        paths: Vec<String>,
        token: String,
        error: &str,
    ) -> Vec<Out> {
        if !error.is_empty() {
            if !self.failed.contains(&backend) {
                self.failed.push(backend);
            }
            return Vec::new();
        }
        self.failed.retain(|id| *id != backend);
        self.report(backend, clip, paths, token);
        Vec::new()
    }

    // A foreign selection the host already ordered in the fork's own monotonic generation: it counts as one more watcher.
    pub fn foreign(&mut self, clip: &str, paths: Vec<String>, token: String) {
        self.report(HOST, clip, paths, token);
    }

    // A paste reads the system selection first while its own watch is down or the watchers disagree.
    pub fn read_for_paste(&mut self, i18n: &I18n, backend: u64, pending: PendingPaste) -> (Vec<Out>, ReadOut) {
        if self.reads_now(backend) {
            return (Vec::new(), ReadOut::Now);
        }
        if self.paste_waiting(backend) {
            let said = Said { text: words::reading(i18n), error: false, paste_hint: false };
            return (vec![Out::Say(said.clone())], ReadOut::Busy(said));
        }
        self.get_sequence += 1;
        let wait = GetWait {
            backend,
            generation: self.generation,
            sequence: self.get_sequence,
            crossed: false,
            passed: String::new(),
        };
        self.gets.push(wait);
        self.paste_waits.push(PasteWait { backend, pending });
        (vec![Out::Send(clip_get_line())], ReadOut::Wait)
    }

    // A newer local set, a later accepted read or a selection from a watcher past the anchor outranks this reply, unless it names that very selection; a displaced set still unanswered or a slower watcher does not.
    pub fn on_get(
        &mut self,
        backend: u64,
        ok: bool,
        clip: &str,
        paths: Vec<String>,
        token: String,
    ) -> (Vec<Out>, Vec<PendingPaste>) {
        let Some(waiting) = self.take_get(backend) else {
            return (Vec::new(), Vec::new());
        };
        let mut pendings = Vec::new();
        if let Some(wait) = self.take_paste_wait(backend) {
            pendings.push(wait.pending);
        }
        let mut named = None;
        if ok {
            let clip_read = Arc::new(Self::replace(clip, paths, token));
            self.read(&waiting, Arc::clone(&clip_read), Beside::read(clip));
            named = Some(clip_read);
        }
        self.drop_spent(named.as_deref());
        (Vec::new(), pendings)
    }

    // A failed clear names the system clipboard; a refused one is still said.
    pub fn on_clear(&mut self, i18n: &I18n, ok: bool, error: &str) -> Vec<Out> {
        if ok {
            return Vec::new();
        }
        vec![Out::Say(Said { text: words::clear_failed(i18n, error), error: true, paste_hint: false })]
    }
}

#[cfg(test)]
#[path = "retention_tests.rs"]
mod retention_tests;

#[cfg(test)]
#[path = "image_tests.rs"]
mod image_tests;
