//! A bounded LRU of prepared rows: a row entering the viewport is shaped once, a visible row never again.
use super::{
    marks::{ClipMark, Mark},
    NameInk,
};
use crate::navigation::sort::Size;
use flea::protocol::RowFacts;
use foldhash::HashMap;
use gpui::{Font, GlyphRun, LineLayout, Pixels};
use std::{cell::OnceCell, collections::VecDeque, rc::Rc, sync::Arc};

/// One row's shaped cells as glyph runs whose tiles the window keeps; colour is chosen at paint, so the cursor reshapes nothing.
pub struct Prepared {
    pub label: String,
    pub shaped_label: Option<String>,
    pub rtl: bool,
    pub size_text: String,
    pub date_text: String,
    pub created_text: String,
    pub location: GlyphRun,
    pub name: GlyphRun,
    pub size: GlyphRun,
    pub date: GlyphRun,
    pub created: GlyphRun,
    pub mode: GlyphRun,
    pub kind: GlyphRun,
    pub mark: Mark,
    pub ink: NameInk,
    /// The match run's byte range in shaped_label, or label when no controls were inserted.
    pub run: Option<(usize, usize)>,
    /// Matched byte ranges in the same label as run.
    pub letters: Vec<(usize, usize)>,
    pub washes: Vec<(Pixels, Pixels)>,
    /// The name with its run in bold, shaped the first time the cursor rests on this row.
    pub bold: OnceCell<GlyphRun>,
    pub(crate) width_sensitive: bool,
    pub(crate) name_inset: usize,
}

impl Default for Prepared {
    fn default() -> Self {
        let empty = Arc::new(LineLayout::default());
        Self {
            label: String::new(),
            shaped_label: None,
            rtl: false,
            size_text: String::new(),
            date_text: String::new(),
            created_text: String::new(),
            location: GlyphRun::new(Arc::clone(&empty)),
            name: GlyphRun::new(Arc::clone(&empty)),
            size: GlyphRun::new(Arc::clone(&empty)),
            date: GlyphRun::new(Arc::clone(&empty)),
            created: GlyphRun::new(Arc::clone(&empty)),
            mode: GlyphRun::new(Arc::clone(&empty)),
            kind: GlyphRun::new(empty),
            mark: Mark::File,
            ink: NameInk::Foreground,
            run: None,
            letters: Vec::new(),
            washes: Vec::new(),
            bold: OnceCell::new(),
            width_sensitive: false,
            name_inset: 0,
        }
    }
}

/// What every cached row was shaped for: the face, the name and cell budgets, the scale and the text revision.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shaping {
    pub listing: usize,
    pub font: Font,
    pub body: Pixels,
    pub caption: Pixels,
    pub name_cells: usize,
    /// The body face's digit advance, one cell's pixels; zero leaves names to the cell recipe alone.
    pub advance: f32,
    /// The name's budget on a row whose clip mark takes the gap and the mark beside it.
    pub clip_cells: usize,
    /// Each column's budget in caption cells, zero where the column is not drawn.
    pub cells: [usize; 5],
    pub scale: f32,
    pub text: u64,
    pub languages: bool,
}

/// What besides its facts one row was shaped from: a folder's walked size, whether a clip mark narrows its name, and a drop caption's name budget.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extra {
    pub walked: Option<Size>,
    pub clipped: bool,
    pub drop: Option<usize>,
}

// A revision no clipboard or walk ever has, so a row shaped without one always resolves its marks again.
const UNRESOLVED: Revision = (u64::MAX, u64::MAX, usize::MAX);

/// The clipboard's revision, the walk's revision and the listing a row's marks were resolved against.
pub type Revision = (u64, u64, usize);

// A prepared row with the facts it was shaped from, since a window refresh re-states rows within one listing.
struct Entry {
    facts: RowFacts,
    extra: Extra,
    prepared: Rc<Prepared>,
    used: u64,
    revision: Revision,
    clip: Option<ClipMark>,
}

impl Entry {
    fn fits(&self, shaping: &Shaping) -> bool {
        let prepared = &self.prepared;
        if prepared.width_sensitive || self.extra.drop.is_some() {
            return false;
        }
        let cells = if self.extra.clipped {
            shaping.clip_cells
        } else {
            shaping.name_cells
        };
        let cells = cells.saturating_sub(prepared.name_inset);
        if shaping.advance > 0. {
            f32::from(prepared.name.line().width)
                <= cells as f32 * shaping.advance + super::fit::FIT_SLACK
        } else {
            super::cell_count(&prepared.label) <= cells
        }
    }
}

const ORDER_SLACK: usize = 4;
const MIN_ORDER_LIMIT: usize = 64;
pub(crate) const CAPTION_CAP: usize = 512;

#[derive(Default)]
pub(crate) struct CaptionCache(HashMap<Box<str>, Arc<LineLayout>>);

impl CaptionCache {
    pub(crate) fn shape(
        &mut self,
        value: &str,
        layout: impl FnOnce() -> Arc<LineLayout>,
    ) -> Arc<LineLayout> {
        if let Some(hit) = self.0.get(value) {
            return Arc::clone(hit);
        }
        if self.0.len() >= CAPTION_CAP {
            self.0.clear();
        }
        let line = layout();
        self.0.insert(Box::from(value), Arc::clone(&line));
        line
    }
}

fn order_limit(capacity: usize) -> usize {
    capacity.saturating_mul(ORDER_SLACK).max(MIN_ORDER_LIMIT)
}

#[derive(Default)]
pub struct RowCache {
    shaping: Option<Shaping>,
    entries: HashMap<usize, Entry>,
    captions: CaptionCache,
    // Monotonic (row index, touch stamp) queue for amortized O(1) LRU eviction; stale stamps skip on pop.
    order: VecDeque<(usize, u64)>,
    clock: u64,
    capacity: usize,
    pub hits: u64,
    pub misses: u64,
    pub peak: usize,
    #[cfg(test)]
    fallback_scans: usize,
}

impl RowCache {
    /// Retain prepared cells by file identity when an in-place answer renumbers rows.
    pub(crate) fn reindex(&mut self, held: &crate::list::pane::Held) {
        if let Some(shaping) = self.shaping.as_mut() {
            shaping.listing = held.listing;
        }
        self.entries = std::mem::take(&mut self.entries)
            .into_values()
            .filter_map(|mut entry| {
                let at = held
                    .rows
                    .iter()
                    .position(|row| row.name == entry.facts.name)?;
                entry.revision = UNRESOLVED;
                Some((held.index_at(at), entry))
            })
            .collect();
        self.order.clear();
        self.order.extend(
            self.entries
                .iter()
                .map(|(&index, entry)| (index, entry.used)),
        );
        self.order
            .make_contiguous()
            .sort_unstable_by_key(|&(_, used)| used);
    }

    /// The facts retained for a prepared row, so observations never mix its frame with a newer reply.
    pub(crate) fn facts(&self, index: usize) -> Option<&RowFacts> {
        self.entries.get(&index).map(|entry| &entry.facts)
    }

    /// Starts a frame and keeps rows whose prepared cells still fit.
    pub fn begin(&mut self, shaping: &Shaping, capacity: usize) {
        if self.shaping.as_ref() != Some(shaping) {
            if let Some(old) = self.shaping.as_ref() {
                if old.font != shaping.font
                    || old.caption != shaping.caption
                    || old.scale != shaping.scale
                {
                    self.captions.0.clear();
                }
                let mut same = old.clone();
                same.name_cells = shaping.name_cells;
                same.clip_cells = shaping.clip_cells;
                if same == *shaping {
                    self.entries.retain(|_, entry| entry.fits(shaping));
                } else {
                    self.entries.clear();
                    self.order.clear();
                }
            }
            self.shaping = Some(shaping.clone());
        }
        self.capacity = capacity.max(1);
        let limit = order_limit(self.capacity);
        if self.order.capacity() < limit {
            self.order.reserve_exact(limit - self.order.len());
        }
        while self.entries.len() > self.capacity {
            self.evict();
        }
    }

    /// The row shaped from exactly these facts: an entry whose facts differ is shaped again, an equal one is reused as is.
    pub fn get_or_prepare(
        &mut self,
        index: usize,
        facts: &RowFacts,
        prepare: impl FnOnce() -> Prepared,
    ) -> Rc<Prepared> {
        self.get_or_prepare_with(index, facts, Extra::default(), prepare)
    }

    /// The same, for a row whose walked size or clip mark also shapes it.
    pub fn get_or_prepare_with(
        &mut self,
        index: usize,
        facts: &RowFacts,
        extra: Extra,
        prepare: impl FnOnce() -> Prepared,
    ) -> Rc<Prepared> {
        self.prepare_row(index, facts, extra, |_| prepare())
    }

    fn prepare_row(
        &mut self,
        index: usize,
        facts: &RowFacts,
        extra: Extra,
        prepare: impl FnOnce(&mut CaptionCache) -> Prepared,
    ) -> Rc<Prepared> {
        self.clock += 1;
        let stamp = self.clock;
        if let Some(entry) = self.entries.get_mut(&index) {
            if entry.facts == *facts && entry.extra == extra {
                entry.used = stamp;
                let prepared = Rc::clone(&entry.prepared);
                self.hits += 1;
                self.record_use(index, stamp);
                return prepared;
            }
            self.misses += 1;
            let prepared = Rc::new(prepare(&mut self.captions));
            entry.facts.clone_from(facts);
            entry.extra = extra;
            entry.prepared = Rc::clone(&prepared);
            entry.used = stamp;
            entry.revision = UNRESOLVED;
            self.record_use(index, stamp);
            return prepared;
        }
        self.misses += 1;
        if self.entries.len() >= self.capacity {
            self.evict();
        }
        let prepared = Rc::new(prepare(&mut self.captions));
        let entry = Entry {
            facts: facts.clone(),
            extra,
            prepared: Rc::clone(&prepared),
            used: stamp,
            revision: UNRESOLVED,
            clip: None,
        };
        self.entries.insert(index, entry);
        self.record_use(index, stamp);
        self.peak = self.peak.max(self.entries.len());
        prepared
    }

    /// Reuse resolved marks and sizes by revision, with the drop target's (plain, clipped) budget chosen by whether its clip mark draws.
    pub(crate) fn get_or_prepare_marked(
        &mut self,
        index: usize,
        facts: &RowFacts,
        revision: Revision,
        drop: Option<(usize, usize)>,
        resolve: impl FnOnce() -> (Extra, Option<ClipMark>),
        prepare: impl FnOnce(Extra, &mut CaptionCache) -> Prepared,
    ) -> (Rc<Prepared>, Extra, Option<ClipMark>) {
        if let Some(entry) = self.entries.get_mut(&index) {
            let budget =
                drop.map(|(plain, clipped)| if entry.clip.is_some() { clipped } else { plain });
            if entry.revision == revision && entry.extra.drop == budget && entry.facts == *facts {
                self.clock += 1;
                let stamp = self.clock;
                entry.used = stamp;
                let out = (Rc::clone(&entry.prepared), entry.extra, entry.clip);
                self.hits += 1;
                self.record_use(index, stamp);
                return out;
            }
        }
        let (resolved, clip) = resolve();
        let drop = drop.map(|(plain, clipped)| if clip.is_some() { clipped } else { plain });
        let extra = Extra { drop, ..resolved };
        let prepared = self.prepare_row(index, facts, extra, |captions| prepare(extra, captions));
        if let Some(entry) = self.entries.get_mut(&index) {
            entry.revision = revision;
            entry.clip = clip;
        }
        (prepared, extra, clip)
    }

    /// Rows shaped and held now, read by the bench seam's report, IPC and the tests.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn order_len(&self) -> usize {
        self.order.len()
    }

    fn record_use(&mut self, index: usize, stamp: u64) {
        let limit = order_limit(self.capacity);
        if self.order.len() >= limit {
            self.order.retain(|&(key, used)| {
                self.entries
                    .get(&key)
                    .is_some_and(|entry| entry.used == used)
            });
        }
        self.order.push_back((index, stamp));
    }

    fn evict(&mut self) {
        while let Some((index, used)) = self.order.pop_front() {
            if self
                .entries
                .get(&index)
                .is_some_and(|entry| entry.used == used)
            {
                self.entries.remove(&index);
                return;
            }
        }
        #[cfg(test)]
        {
            self.fallback_scans += 1;
        }
        if let Some(oldest) = self
            .entries
            .iter()
            .min_by_key(|(_, entry)| entry.used)
            .map(|(index, _)| *index)
        {
            self.entries.remove(&oldest);
        }
    }
}

#[cfg(test)]
#[path = "cache_tests.rs"]
mod tests;
