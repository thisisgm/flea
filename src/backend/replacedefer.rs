// A transfer's deferred Replace session: trash each replaced item now, attribute every one to its gio entry at settle.
use crate::backend::opsreq::destdir;
use crate::backend::trash::NewEntries;
use crate::backend::undo::Step;
use crate::error::FleaError;
use flea::bytename::ExactText as _;
use foldhash::HashMap;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

#[cfg(test)]
thread_local! {
    static SETTLE_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn note_visit() {
    SETTLE_VISITS.with(|v| v.set(v.get() + 1));
}

#[cfg(not(test))]
#[inline]
fn note_visit() {}

#[cfg(test)]
pub(crate) fn test_take_settle_visits() -> usize {
    SETTLE_VISITS.with(|v| v.replace(0))
}

struct Slots {
    first: usize,
    empty: VecDeque<usize>,
}

// Indexes Trashed steps once per settle so each replaced path finds its slot in O(1).
fn index_steps(steps: &[Step]) -> HashMap<PathBuf, Slots> {
    let mut out: HashMap<PathBuf, Slots> = HashMap::default();
    for (idx, step) in steps.iter().enumerate() {
        note_visit();
        if let Step::Trashed(existing) = step {
            if let Some(slot) = out.get_mut(&existing.original) {
                if existing.uri.is_empty() {
                    slot.empty.push_back(idx);
                }
            } else {
                let mut empty = VecDeque::new();
                if existing.uri.is_empty() {
                    empty.push_back(idx);
                }
                out.insert(existing.original.clone(), Slots { first: idx, empty });
            }
        }
    }
    out
}

// Built lazily only when a gio settle falls back to recording before-URIs.
fn index_before(before: &[crate::backend::trash::Entry]) -> HashMap<&Path, Vec<String>> {
    let mut out: HashMap<&Path, Vec<String>> = HashMap::default();
    for entry in before {
        note_visit();
        out.entry(entry.original.as_path())
            .or_default()
            .push(entry.uri.clone());
    }
    out
}

// One merge's replaces under a single before/after list pair: each gio trash stays synchronous, so N replaces cost 2 lists instead of 2N, and a marked put-back restores at settle.
pub(crate) struct Deferred {
    before: Option<Vec<crate::backend::trash::Entry>>,
    listed: bool,
    // Each trashed path with the local time its trash began, so an unattributed step names when it went, not when the batch settled.
    trashed: Vec<(PathBuf, String)>,
    // First home Trash URI per path, preserving linear scan order.
    home: HashMap<PathBuf, String>,
    // Newest trash start time per path, preserving reverse scan order.
    newest: HashMap<PathBuf, String>,
    // The Trash and parent folders an in-process rename left unsynced, synced once when the batch settles.
    unsynced: std::collections::BTreeSet<PathBuf>,
    pinned_unsynced: crate::backend::homerestore::PinnedSyncSet,
    // Whether the first renamed item's folder, which shares the home Trash's filesystem, is on a drive Flea confirms.
    trash_durable: Option<bool>,
    // Mount table and per-mount checks reused across one Replace batch's topdir Trash renames.
    topdir: Option<crate::backend::topdirtrash::Batch>,
    // Per-folder casefold flag keyed by path and verified against live (dev, ino) so remounts or symlink swaps re-probe.
    folds_cache: HashMap<PathBuf, (u64, u64, bool)>,
}

impl Deferred {
    pub(crate) fn begin() -> Deferred {
        // The first list waits for the first trash, so a batch that replaces nothing lists nothing.
        Deferred {
            before: None,
            listed: false,
            trashed: Vec::new(),
            home: HashMap::default(),
            newest: HashMap::default(),
            unsynced: std::collections::BTreeSet::new(),
            pinned_unsynced: crate::backend::homerestore::PinnedSyncSet::default(),
            trash_durable: None,
            topdir: None,
            folds_cache: HashMap::default(),
        }
    }
    // Resolves dst's on-disk spelling using a per-batch folds cache verified against parent's live (dev, ino).
    pub(crate) fn spelled(&mut self, dst: &Path) -> PathBuf {
        self.pinned_unsynced.reserve_for(dst.parent().unwrap_or(dst), 2);
        let Ok(target) = destdir::resolve_held_existing(dst) else {
            return dst.to_path_buf();
        };
        let key_parent = dst.parent();
        let resolved = crate::backend::fatnames::casefold::spelled_with(target.path(), |dir| {
            self.folder_folds(key_parent.unwrap_or(dir), dir)
        });
        if target.path() == dst {
            resolved
        } else {
            resolved
                .file_name()
                .map_or_else(|| dst.to_path_buf(), |leaf| dst.with_file_name(leaf))
        }
    }
    fn folder_folds(&mut self, key_dir: &Path, live_dir: &Path) -> bool {
        use std::os::unix::fs::MetadataExt;
        let Ok(meta) = live_dir.metadata() else {
            return crate::backend::fatnames::casefold::folds(live_dir);
        };
        let (dev, ino) = (meta.dev(), meta.ino());
        if let Some(&(cached_dev, cached_ino, cached)) = self.folds_cache.get(key_dir)
            && cached_dev == dev
            && cached_ino == ino
        {
            return cached;
        }
        let value = crate::backend::fatnames::casefold::folds(live_dir);
        self.folds_cache.insert(key_dir.to_path_buf(), (dev, ino, value));
        value
    }
    // Trash one replaced file now, refusing a path already gone before gio runs, the Issue 88 rule.
    pub(crate) fn trash_one(
        &mut self,
        dst: &Path,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<(), String> {
        self.pinned_unsynced.reserve_for(dst.parent().unwrap_or(dst), 2);
        let target = destdir::resolve_held_existing(dst)
            .map_err(|_| crate::backend::collide::TRASH_REFUSED.to_string())?;
        // A refusal for any other reason keeps today's message, whatever gio answered.
        if target.path().symlink_metadata().is_err() {
            return Err(crate::backend::collide::TRASH_REFUSED.to_string());
        }
        drop(target);
        // A folder the asker named by its identity keeps the shorter chain, which leaves a slow server's small items to the home Trash.
        let by_proof = destdir::is_proved(dst);
        if destdir::is_held(dst) && !by_proof {
            return destdir::trash_held(
                dst,
                cancel,
                &mut self.unsynced,
                Some(&mut self.pinned_unsynced),
                &mut self.trash_durable,
                &mut self.topdir,
            )
            .map(|entry| self.keep_home(dst, entry));
        }
        // A location with no Trash of its own keeps the old item in the home Trash, which names its own entry, so it needs no list.
        let shown = destdir::spelled(dst);
        if !crate::backend::hometrash::trashable(&shown) {
            return crate::backend::hometrash::trash_to_home(dst, cancel)
                .map(|entry| self.keep_home(dst, entry));
        }
        // An item on the home Trash's own filesystem is renamed there in-process, which also names its own entry.
        if let Some(moved) = crate::backend::hometrash::rename_to_home_batched(
            dst,
            &mut self.unsynced,
            Some(&mut self.pinned_unsynced),
            &mut self.trash_durable,
        ) {
            return moved.map(|entry| self.keep_home(dst, entry));
        }
        // Supported mounts rename into their own Trash without starting gio.
        let topdir = self
            .topdir
            .get_or_insert_with(crate::backend::topdirtrash::Batch::read);
        if let Some(moved) = crate::backend::topdirtrash::rename_for_replace_batched(
            topdir,
            dst,
            &mut self.unsynced,
            Some(&mut self.pinned_unsynced),
            cancel,
        ) {
            return moved.map(|entry| self.keep_home(dst, entry));
        }
        if !self.listed {
            self.before = crate::backend::trash::list();
            self.listed = true;
        }
        // Without the before list no settle can attribute, so the Replace is refused before anything moves.
        if self.before.is_none() {
            return Err(crate::backend::collide::TRASH_REFUSED.to_string());
        }
        // Stamped before gio runs, as a chunk is, so the deletion date falls after it and undo's window starts there.
        let began = crate::backend::hometrash::deletion_date_local();
        self.pinned_unsynced.reserve_for(dst.parent().unwrap_or(dst), 2);
        let target = destdir::resolve_held_existing(dst).map_err(|_| crate::backend::collide::TRASH_REFUSED.to_string())?;
        // gio takes the item by its name, so that name must still lead to the item in the held folder.
        if by_proof && !same_place(target.path(), &shown) {
            return Err(crate::backend::collide::TRASH_REFUSED.to_string());
        }
        let _ = crate::backend::trash::gio(&["trash", "--", &shown.exact_text()]);
        if !matches!(target.path().symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
            return Err(crate::backend::collide::TRASH_REFUSED.to_string());
        }
        self.newest.insert(dst.to_path_buf(), began.clone());
        self.trashed.push((dst.to_path_buf(), began));
        Ok(())
    }
    // Records a home Trash entry with its own URI, so neither attribute nor settle lists for it.
    fn keep_home(&mut self, dst: &Path, entry: crate::backend::trash::Entry) {
        let began = crate::backend::hometrash::deletion_date_local();
        self.home.entry(dst.to_path_buf()).or_insert(entry.uri);
        self.newest.insert(dst.to_path_buf(), began.clone());
        self.trashed.push((dst.to_path_buf(), began));
    }
    // One list now attributes one failed replace, so its put-back restores at once.
    pub(crate) fn attribute(&self, dst: &Path) -> crate::backend::trash::Entry {
        // A home Trash entry carries its own URI, so no gio list can attribute it.
        if let Some(uri) = self.home.get(dst) {
            return crate::backend::trash::Entry {
                original: dst.to_path_buf(),
                uri: uri.clone(),
                before: Vec::new(),
                trashed_at: String::new(),
                folder: None,
            };
        }
        let after = crate::backend::trash::list();
        self.before
            .as_ref()
            .zip(after.as_ref())
            .and_then(|(b, a)| NewEntries::between(b, a).first(&destdir::spelled(dst)).cloned())
            .unwrap_or_else(|| match self.before_uris(dst) {
                Some(uris) => crate::backend::trash::Entry::unresolved(
                    dst.to_path_buf(),
                    uris,
                    self.trashed_at(dst),
                ),
                None => crate::backend::trash::Entry::unresolved(
                    dst.to_path_buf(),
                    Vec::new(),
                    String::new(),
                ),
            })
    }
    // The before list's URIs for this one path, so an unattributed settle still resolves at undo; None when that list was never read.
    fn before_uris(&self, dst: &Path) -> Option<Vec<String>> {
        self.before
            .as_ref()
            .map(|before| crate::backend::trash::uris_at(before, &destdir::spelled(dst)))
    }
    // The time this path's newest trash began; a path this session never trashed takes the time now.
    fn trashed_at(&self, dst: &Path) -> String {
        self.newest
            .get(dst)
            .cloned()
            .unwrap_or_else(crate::backend::hometrash::deletion_date_local)
    }
    // The renames' folders sync once, then one list-after attributes every trashed path whose step is still journaled.
    pub(crate) fn settle(&mut self, steps: &mut [Step]) -> std::io::Result<()> {
        let sync_res = self.pinned_unsynced.sync_all();
        crate::backend::hometrash::sync_folders(&mut self.unsynced);
        if self.trashed.is_empty() {
            return sync_res;
        }
        let home = std::mem::take(&mut self.home);
        self.newest.clear();
        // A batch whose every Replace went to the home Trash already holds each URI, so it lists nothing.
        let after = if self.trashed.iter().all(|(dst, _)| {
            note_visit();
            home.contains_key(dst)
        }) {
            None
        } else {
            match crate::backend::trash::list() {
                // One retry, so a single dropped list does not strand every Replace in the batch.
                None => crate::backend::trash::list(),
                some => some,
            }
        };
        let listed = self
            .before
            .as_ref()
            .zip(after.as_ref())
            .map(|(b, a)| NewEntries::between(b, a));
        let mut slots = index_steps(steps);
        let mut before_by_path: Option<HashMap<&Path, Vec<String>>> = None;
        for (dst, at) in std::mem::take(&mut self.trashed) {
            note_visit();
            // A home Trash entry carries its own URI, so it lands here and never in the gio pairing.
            if let Some(uri) = home.get(&dst) {
                if let Some(slot) = slots.get(&dst)
                    && let Step::Trashed(existing) = &mut steps[slot.first]
                {
                    existing.uri.clone_from(uri);
                }
                continue;
            }
            let found = listed.as_ref().and_then(|new| new.first(&destdir::spelled(&dst)));
            let Some(slot) = slots.get_mut(&dst) else {
                continue;
            };
            let Some(&idx) = slot.empty.front() else {
                continue;
            };
            if let Step::Trashed(existing) = &mut steps[idx] {
                match found {
                    Some(entry) => {
                        existing.uri.clone_from(&entry.uri);
                        if !existing.uri.is_empty() {
                            slot.empty.pop_front();
                        }
                    }
                    // The path and the time stay, so undo resolves the URI from a fresh list.
                    None => {
                        if let Some(before) = self.before.as_deref() {
                            let by_path =
                                before_by_path.get_or_insert_with(|| index_before(before));
                            existing.before =
                                by_path.get(&*destdir::spelled(&dst)).cloned().unwrap_or_default();
                            existing.trashed_at.clone_from(&at);
                        }
                    }
                }
            }
        }
        sync_res
    }
}

fn same_place(held: &Path, shown: &Path) -> bool {
    let item = |path: &Path| path.symlink_metadata().ok().map(|meta| crate::backend::undo::ItemIdentity::record(&meta));
    item(held).zip(item(shown)).is_some_and(|(held, shown)| held.same_item(&shown))
}

// Replace through the batch's deferred session: trash now, journal now, and a failed landing attributes its own entry and puts it back at once like the old path did.
pub(crate) fn replacing_deferred(
    dst: &Path,
    steps: &mut Vec<Step>,
    deferred: &mut Deferred,
    cancel: &std::sync::atomic::AtomicBool,
    land: impl FnOnce(&mut Vec<Step>) -> Result<(), FleaError>,
) -> Result<(), FleaError> {
    // On a case-insensitive drive A.txt replaces a.txt, which goes to Trash and comes back under its own spelling.
    let held = deferred.spelled(dst);
    let dst = held.as_path();
    if let Err(reason) = deferred.trash_one(dst, cancel) {
        return Err(FleaError { where_: "transfer".into(), path: dst.to_string_lossy().into(), msg: reason });
    }
    let at = steps.len();
    steps.push(Step::Trashed(crate::backend::trash::Entry::unresolved(dst.to_path_buf(), Vec::new(), String::new())));
    let mut outcome = land(steps);
    if outcome.is_err() {
        deferred.pinned_unsynced.flush_retain_error();
        if crate::backend::collide::put_back_vacant(dst, steps, at) {
            let entry = deferred.attribute(dst);
            if let Step::Trashed(slot) = &mut steps[at] { slot.uri.clone_from(&entry.uri); }
            match crate::backend::trash::restore(&entry) {
                Ok(()) => steps.truncate(at),
                Err(restore) if restore.where_ == crate::backend::homerestore::RESTORED_UNCONFIRMED => {
                    steps.truncate(at);
                    deferred.pinned_unsynced.note_error(std::io::Error::other(restore.msg.clone()));
                    if let Err(error) = &mut outcome && !crate::backend::collide::cancelled(&error.msg) {
                        error.msg.push_str(&format!("; {}", restore.msg));
                    }
                }
                Err(restore) => if let Err(error) = &mut outcome {
                    error.msg.push_str(&format!("{} ({})", crate::backend::collide::STILL_IN_TRASH, restore.msg));
                },
            }
        }
    }
    outcome
}

#[cfg(test)]
#[path = "replacedefer_tests.rs"]
mod tests;
