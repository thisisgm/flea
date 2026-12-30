//! One tile's shaped caption and match boxes, kept in an LRU bounded to the drawn tiles plus the cache rows.
use super::{
    captions::{self, LineMark},
    geometry::Rect,
};
use crate::row::{filename, marks::Mark};
use flea::protocol::RowFacts;
use foldhash::HashMap;
use gpui::{Font, GlyphRun, Hsla, Pixels, SharedString, TextRun, Window};
use std::{collections::BTreeSet, ops::Range, rc::Rc};

/// One drawn caption line: its glyphs, its bytes in the caption, and the width a centred line is placed by.
pub struct Line {
    pub run: GlyphRun,
    pub range: Range<usize>,
    pub centred: f32,
    indices: filename::Indices,
    rtl: bool,
    suffix_at: Option<usize>,
}

/// A tile's caption as GridNames breaks it, shaped once, with its mark; colour is chosen at paint.
pub struct Tile {
    pub(super) name: String,
    icon: String,
    mode: u32,
    per_line: usize,
    count: usize,
    pub caption: String,
    pub lines: Vec<Line>,
    pub mark: Mark,
    pub elided: bool,
    pub widest: f32,
    /// A tall script writes the caption, so its lines stand further apart and its marks may hang below them.
    pub tall: bool,
}

#[path = "tile_tall.rs"]
mod tall;

impl Tile {
    // QQuickText's integer lineHeightOffset retains the rounded font extents beyond the fixed pitch.
    pub fn text_height(&self, count: usize, pitch: f32) -> f32 {
        let count = count.min(self.lines.len());
        if count == 0 {
            return 0.;
        }
        let natural = self.lines[..count]
            .iter()
            .map(|line| {
                let run = line.run.line();
                f32::from(run.ascent).ceil() + f32::from(run.descent).abs().ceil()
            })
            .fold(0., f32::max);
        count as f32 * pitch + (natural - pitch).max(0.).trunc()
    }
}

/// What every cached tile was shaped for; any change drops them all.
#[derive(Clone, Debug, PartialEq)]
pub struct Shaping {
    pub listing: usize,
    pub font: Font,
    pub size: Pixels,
    pub scale: f32,
}

fn trim_caption_end(text: &str) -> &str {
    text.trim_end_matches(|ch: char| ch.is_whitespace() || ch == '\u{feff}')
}

fn shaped(
    text: &str,
    range: Range<usize>,
    font: &Font,
    style: (bool, Option<usize>, &[Range<usize>]),
    size: Pixels,
    window: &Window,
) -> Line {
    let (rtl, suffix_at, marks) = style;
    let trimmed = trim_caption_end(text);
    let suffix = suffix_at.and_then(|at| trimmed.get(at..));
    let (label, indices) = filename::display_with_suffix(trimmed, rtl, suffix);
    let text_system = window.text_system();
    let mut spans: Vec<(usize, usize)> = marks
        .iter()
        .filter_map(|mark| {
            let start = mark.start.min(trimmed.len());
            let end = mark.end.min(trimmed.len());
            (start < end).then(|| indices.span((start, end)))
        })
        .collect();
    let layout = if !spans.is_empty() {
        spans.sort_unstable();
        let runs = crate::columns::cache::bold_runs(&label, &spans, font);
        text_system.layout_line(label.as_ref(), size, &runs, None)
    } else {
        let run = TextRun {
            len: label.len(),
            font: font.clone(),
            color: Hsla::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        text_system.layout_line(label.as_ref(), size, &[run], None)
    };
    let run = GlyphRun::new(layout);
    let centred = f32::from(run.line().width);
    Line {
        run,
        range,
        centred,
        indices,
        rtl,
        suffix_at,
    }
}

/// A tile under this frame's overlay: a path-named row captions its last segment, still keyed by its whole name.
pub fn prepare_for(
    overlay: &super::element::Overlay,
    row: &RowFacts,
    per_line: usize,
    count: usize,
    shaping: &Shaping,
    window: &Window,
) -> Tile {
    if !overlay.leaf {
        return prepare(row, per_line, count, shaping, window);
    }
    let leaf = RowFacts {
        name: row.name.rsplit('/').next().unwrap_or(&row.name).to_owned(),
        ..row.clone()
    };
    Tile {
        name: row.name.clone(),
        ..prepare(&leaf, per_line, count, shaping, window)
    }
}

/// Breaks the name for this many cells and lines and shapes each line; a dead budget hands the whole name over as one line.
pub fn prepare(
    row: &RowFacts,
    per_line: usize,
    count: usize,
    shaping: &Shaping,
    window: &Window,
) -> Tile {
    let budget = if per_line == 0 {
        f64::NAN
    } else {
        per_line as f64
    };
    let shown = crate::row::shown_name(&row.name);
    let rtl = filename::is_rtl(&shown);
    let tall = crate::row::is_tall(&shown);
    let wrap = |widths: &captions::Widths| {
        let (caption, suffix_at) = captions::caption(&shown, budget, count as f64, rtl, widths);
        (caption.into_owned(), suffix_at)
    };
    let (caption, suffix_at) = if tall && !rtl {
        tall::with_widths(&shown, shaping, window, wrap)
    } else {
        wrap(&captions::CELLS)
    };
    let mut lines = Vec::with_capacity(count);
    let mut at = 0;
    for text in caption.split('\n') {
        let range = at..at + text.len();
        let suffix = suffix_at
            .filter(|&dot| dot < range.end)
            .map(|dot| dot.saturating_sub(at));
        at = range.end + 1;
        lines.push(shaped(
            text,
            range,
            &shaping.font,
            (rtl, suffix, &[]),
            shaping.size,
            window,
        ));
    }
    let elided = !caption.split('\n').flat_map(str::chars).eq(shown.chars());
    Tile {
        name: row.name.clone(),
        icon: row.icon.clone(),
        mode: row.mode,
        per_line,
        count,
        widest: lines.iter().map(|line| line.centred).fold(0., f32::max),
        caption,
        lines,
        mark: Mark::for_facts(row, false),
        elided,
        tall,
    }
}

/// The visual wash boxes, in label pixels and centred with their caption lines.
pub fn washes(tile: &Tile, marks: &[LineMark], label_width: f32, line_height: f32) -> Vec<Rect> {
    let mut out = Vec::new();
    for mark in marks {
        let Some(line) = tile.lines.get(mark.line) else {
            continue;
        };
        let trimmed_len = trim_caption_end(&tile.caption[line.range.clone()]).len();
        let start = mark.run.start.min(trimmed_len);
        let end = mark.run.end.min(trimmed_len);
        if start >= end {
            continue;
        }
        let layout = line.run.line();
        let bytes = line.indices.span((start, end));
        let height = f32::from(layout.ascent + layout.descent).ceil();
        let centred = line.centred;
        for (from, to) in filename::washes(layout, &[bytes], line.rtl) {
            out.push(Rect {
                x: (label_width - centred) / 2. + f32::from(from),
                y: mark.line as f32 * line_height,
                width: f32::from(to - from),
                height,
            });
        }
    }
    out
}

/// The cursor tile's lines with the typed run set bold instead of washed; a line the run misses stays as shaped.
pub fn bold(
    tile: &Tile,
    marks: &[LineMark],
    shaping: &Shaping,
    window: &Window,
) -> [Option<Line>; 2] {
    let mut per_line: [Vec<Range<usize>>; 2] = [Vec::new(), Vec::new()];
    for mark in marks {
        if let Some(bucket) = per_line.get_mut(mark.line) {
            bucket.push(mark.run.clone());
        }
    }
    let mut out = [None, None];
    for (idx, line_marks) in per_line.iter().enumerate() {
        if line_marks.is_empty() {
            continue;
        }
        let Some(line) = tile.lines.get(idx) else {
            continue;
        };
        let text = &tile.caption[line.range.clone()];
        out[idx] = Some(shaped(
            text,
            line.range.clone(),
            &shaping.font,
            (line.rtl, line.suffix_at, line_marks.as_slice()),
            shaping.size,
            window,
        ));
    }
    out
}

/// The label width and line pitch a caption is laid out at.
type Laid = (f32, f32);

struct Entry {
    tile: Rc<Tile>,
    used: u64,
    washes: Option<(SharedString, Laid, Rc<[Rect]>)>,
}

/// Prepared tiles by listing row; a tile is reused only while its name, cells and line count are unchanged.
#[derive(Default)]
pub struct TileCache {
    shaping: Option<Shaping>,
    entries: HashMap<usize, Entry>,
    recency: BTreeSet<(u64, usize)>,
    clock: u64,
    capacity: usize,
    pub hits: u64,
    pub misses: u64,
    pub peak: usize,
}

impl TileCache {
    /// Starts a frame: a new shaping clears the tiles, and the bound follows the drawn tiles plus the cache rows.
    pub fn begin(&mut self, shaping: &Shaping, capacity: usize) {
        if self.shaping.as_ref() != Some(shaping) {
            self.entries.clear();
            self.recency.clear();
            self.shaping = Some(shaping.clone());
        }
        self.capacity = capacity.max(1);
        while self.entries.len() > self.capacity && self.evict() {}
    }

    /// Tiles held now, never above the bound begin set.
    pub fn size(&self) -> usize {
        self.entries.len()
    }

    /// The tile shaped for exactly this name and budget, shaping it on a miss.
    pub fn get_or_prepare(
        &mut self,
        listing: usize,
        row: &RowFacts,
        budget: (usize, usize),
        prepare: impl FnOnce() -> Tile,
    ) -> Rc<Tile> {
        self.clock += 1;
        if let Some(entry) = self.entries.get_mut(&listing) {
            let tile = &entry.tile;
            if tile.name == row.name
                && tile.icon == row.icon
                && tile.mode == row.mode
                && (tile.per_line, tile.count) == budget
            {
                self.recency.remove(&(entry.used, listing));
                entry.used = self.clock;
                self.recency.insert((entry.used, listing));
                self.hits += 1;
                return Rc::clone(&entry.tile);
            }
        }
        self.misses += 1;
        if !self.entries.contains_key(&listing) && self.entries.len() >= self.capacity {
            self.evict();
        }
        let tile = Rc::new(prepare());
        let replaced = self.entries.insert(
            listing,
            Entry {
                tile: Rc::clone(&tile),
                used: self.clock,
                washes: None,
            },
        );
        if let Some(entry) = replaced {
            self.recency.remove(&(entry.used, listing));
        }
        self.recency.insert((self.clock, listing));
        self.peak = self.peak.max(self.entries.len());
        tile
    }

    /// GridGeometry.heldRow: a row the window left still draws what this index last drew, until a new listing clears the cache.
    pub fn kept(&mut self, listing: usize) -> Option<Rc<Tile>> {
        self.clock += 1;
        let entry = self.entries.get_mut(&listing)?;
        self.recency.remove(&(entry.used, listing));
        entry.used = self.clock;
        self.recency.insert((entry.used, listing));
        Some(Rc::clone(&entry.tile))
    }

    /// The match boxes of a cached tile for this query, label width and line pitch, measured once per set; a resize that keeps the cells still re-centres them.
    pub fn washes(
        &mut self,
        listing: usize,
        query: &SharedString,
        label: Laid,
        measure: impl FnOnce(&Tile) -> Vec<Rect>,
    ) -> Option<Rc<[Rect]>> {
        let entry = self.entries.get_mut(&listing)?;
        match &entry.washes {
            Some((seen, laid, boxes)) if seen == query && *laid == label => Some(Rc::clone(boxes)),
            _ => {
                let boxes = Rc::from(measure(&entry.tile));
                entry.washes = Some((query.clone(), label, Rc::clone(&boxes)));
                Some(boxes)
            }
        }
    }

    fn evict(&mut self) -> bool {
        let Some((_, oldest)) = self.recency.pop_first() else {
            return false;
        };
        self.entries.remove(&oldest);
        true
    }
}

#[cfg(test)]
#[path = "tile_tests.rs"]
mod tests;
