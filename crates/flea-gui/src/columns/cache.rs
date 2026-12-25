//! A track's bounded LRU of prepared rows: a peek row or a listing row is shaped once while it stays near the viewport.
use super::peeks::PeekRow;
use crate::navigation::sort::Size;
use crate::row::{self, marks::Mark};
use flea::protocol::RowFacts;
use foldhash::HashMap;
use gpui::{Font, GlyphRun, Pixels, Window};
use std::{cell::OnceCell, collections::VecDeque, rc::Rc};

#[path = "cache_prepare.rs"]
mod prepare;
pub(crate) use prepare::bold_runs;
use prepare::prepare;

pub fn size_text(facts: &RowFacts, walk: Option<Size>, words: &row::format::Words) -> String {
    row::format::size_text(facts, walk, words)
}

/// One row either track kind draws: a peek answers name, folder flag and icon, a listing row its whole facts.
#[derive(Clone, Copy, Debug)]
pub enum Row<'a> {
    Peek(&'a PeekRow),
    Listing(&'a RowFacts),
}

impl Row<'_> {
    pub fn name(&self) -> &str {
        match self {
            Self::Peek(row) => &row.name,
            Self::Listing(row) => &row.name,
        }
    }

    fn hidden(&self) -> bool {
        match self {
            Self::Peek(row) => row.rule_hidden || row::is_hidden_name(&row.name),
            Self::Listing(row) => row::is_hidden_row(row),
        }
    }

    pub fn dir(&self) -> bool {
        match self {
            Self::Peek(row) => row.dir,
            Self::Listing(row) => row.dir,
        }
    }

    fn mark(&self, languages: bool) -> Mark {
        match self {
            Self::Peek(row) => Mark::for_file(&row.name, row.dir, 0, &row.icon, languages),
            Self::Listing(row) => Mark::for_facts(row, languages),
        }
    }

    fn matches(&self, facts: &Facts) -> bool {
        match (self, facts) {
            (Self::Peek(row), Facts::Peek(held)) => *row == held,
            (Self::Listing(row), Facts::Listing(held)) => *row == held,
            _ => false,
        }
    }

    fn owned(&self) -> Facts {
        match self {
            Self::Peek(row) => Facts::Peek((*row).clone()),
            Self::Listing(row) => Facts::Listing((*row).clone()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Facts {
    Peek(PeekRow),
    Listing(RowFacts),
}

/// One row's shaped cells; colour is chosen at paint, so a cursor or lifted change reshapes nothing.
pub struct Prepared {
    pub plain: GlyphRun,
    /// A folder's name at the chevron budget, None when it fits both.
    pub chevron: Option<GlyphRun>,
    pub size: Option<GlyphRun>,
    pub size_label: String,
    pub location: Option<GlyphRun>,
    pub label: String,
    pub location_label: String,
    pub mark: Mark,
    pub dir: bool,
    pub hidden: bool,
    matches: [Option<MatchedName>; 2],
    width_sensitive: bool,
}

struct MatchedName {
    label: String,
    letters: Vec<(usize, usize)>,
    washes: Vec<(Pixels, Pixels)>,
    bold: OnceCell<GlyphRun>,
}

impl Prepared {
    pub fn name(&self, chevron: bool) -> &GlyphRun {
        self.chevron
            .as_ref()
            .filter(|_| chevron)
            .unwrap_or(&self.plain)
    }

    fn matched(&self, chevron: bool) -> Option<&MatchedName> {
        self.matches[usize::from(chevron && self.chevron.is_some())].as_ref()
    }

    /// The cursor's glyphs are prepared before paint; other rows retain their plain name.
    pub fn name_for(&self, chevron: bool, cursor: bool) -> &GlyphRun {
        self.matched(chevron)
            .filter(|_| cursor)
            .and_then(|name| name.bold.get())
            .unwrap_or_else(|| self.name(chevron))
    }

    pub fn prepare_cursor(&self, font: &Font, body: Pixels, window: &Window) {
        for name in self.matches.iter().flatten() {
            name.bold.get_or_init(|| {
                let runs = prepare::bold_runs(&name.label, &name.letters, font);
                GlyphRun::new(
                    window
                        .text_system()
                        .layout_line(&name.label, body, &runs, None),
                )
            });
        }
    }

    pub fn washes(&self, chevron: bool, cursor: bool) -> &[(Pixels, Pixels)] {
        self.matched(chevron)
            .filter(|_| !cursor)
            .map_or(&[], |matched| matched.washes.as_slice())
    }
}

/// What every cached row was shaped for.
#[derive(Clone, Debug, PartialEq)]
pub struct Shaping {
    pub font: Font,
    pub body: Pixels,
    pub caption: Pixels,
    pub plain_cells: usize,
    pub chevron_cells: usize,
    /// Cells a clip mark takes from either budget: ceil((gap + mark) / advance).
    pub clip_cells: usize,
    pub size: bool,
    pub size_fit_limit: Option<f32>,
    /// ViewState.langMarks: a code file wears its language's logo.
    pub languages: bool,
    pub scale: f32,
    pub words: Rc<row::format::Words>,
    pub locating: bool,
    pub query: Rc<str>,
    pub jump_matches: Option<Rc<[usize]>>,
}

struct Entry {
    cells: (usize, usize),
    facts: Facts,
    clipped: bool,
    walk: Option<Size>,
    prepared: Rc<Prepared>,
    used: u64,
}

impl Entry {
    fn fits(&self, shaping: &Shaping, advance: f32) -> bool {
        if self.cells == (shaping.plain_cells, shaping.chevron_cells) {
            return true;
        }
        if self.prepared.width_sensitive {
            return false;
        }
        let mut cells = shaping.plain_cells;
        if self.clipped || self.prepared.dir {
            cells = cells.min(shaping.chevron_cells);
        }
        if self.clipped {
            cells = cells.saturating_sub(shaping.clip_cells);
        }
        f32::from(self.prepared.plain.line().width) <= cells as f32 * advance + row::FIT_SLACK
    }
}

#[derive(Default)]
pub struct TrackCache {
    shaping: Option<Shaping>,
    entries: HashMap<usize, Entry>,
    order: VecDeque<(usize, u64)>,
    advance: Option<f32>,
    clock: u64,
    capacity: usize,
    pub hits: u64,
    pub misses: u64,
    pub peak: usize,
}

impl TrackCache {
    /// Starts a frame and keeps prepared rows that still fit.
    pub fn begin(&mut self, shaping: &Shaping, capacity: usize) {
        if self.shaping.as_ref() != Some(shaping) {
            if let Some(old) = self.shaping.as_ref() {
                if old.font != shaping.font
                    || old.body != shaping.body
                    || old.scale != shaping.scale
                {
                    self.advance = None;
                }
                let mut same = old.clone();
                same.plain_cells = shaping.plain_cells;
                same.chevron_cells = shaping.chevron_cells;
                if same != *shaping {
                    self.entries.clear();
                    self.order.clear();
                }
            }
            self.shaping = Some(shaping.clone());
        }
        self.capacity = capacity.max(1);
        while self.entries.len() > self.capacity {
            self.evict();
        }
    }

    /// The row shaped from exactly these facts, clip state and folder walk; an equal row is reused as is.
    pub fn get(
        &mut self,
        index: usize,
        row: Row<'_>,
        clipped: bool,
        walk: Option<Size>,
        shaping: &Shaping,
        window: &Window,
    ) -> Rc<Prepared> {
        self.clock += 1;
        let clock = self.clock;
        let advance = *self.advance.get_or_insert_with(|| {
            f32::from(super::paint::digit_advance(
                &shaping.font,
                shaping.body,
                window,
            ))
        });
        if let Some(entry) = self.entries.get_mut(&index).filter(|entry| {
            entry.clipped == clipped
                && entry.walk == walk
                && row.matches(&entry.facts)
                && entry.fits(shaping, advance)
        }) {
            entry.used = clock;
            let prepared = Rc::clone(&entry.prepared);
            self.hits += 1;
            self.record_use(index, clock);
            return prepared;
        }
        self.misses += 1;
        let prepared = Rc::new(prepare(
            index,
            row,
            clipped,
            walk,
            shaping,
            (advance, window),
        ));
        if !self.entries.contains_key(&index) && self.entries.len() >= self.capacity {
            self.evict();
        }
        self.entries.insert(
            index,
            Entry {
                cells: (shaping.plain_cells, shaping.chevron_cells),
                facts: row.owned(),
                clipped,
                walk,
                prepared: Rc::clone(&prepared),
                used: clock,
            },
        );
        self.record_use(index, clock);
        self.peak = self.peak.max(self.entries.len());
        prepared
    }

    /// Drops every row but these, as a hidden view parks.
    pub fn keep(&mut self, live: &[usize]) {
        self.entries.retain(|index, _| live.contains(index));
        self.prune_order();
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    fn record_use(&mut self, index: usize, stamp: u64) {
        if self.order.len() >= self.capacity.saturating_mul(4).max(64) {
            self.prune_order();
        }
        self.order.push_back((index, stamp));
    }

    fn prune_order(&mut self) {
        self.order.retain(|&(index, stamp)| {
            self.entries
                .get(&index)
                .is_some_and(|entry| entry.used == stamp)
        });
    }

    fn evict(&mut self) {
        while let Some((index, stamp)) = self.order.pop_front() {
            if self
                .entries
                .get(&index)
                .is_some_and(|entry| entry.used == stamp)
            {
                self.entries.remove(&index);
                break;
            }
        }
    }
}

#[cfg(test)]
#[path = "cache_tests.rs"]
mod tests;
