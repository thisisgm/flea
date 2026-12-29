//! Quick Look and the preview column show the sheet, name and first code example
//! together. Only the other languages need a follow-up request.
use crate::i18n::I18n;
pub use crate::ui_logic_preview_core::kinds::is_font;
use std::sync::atomic::{AtomicU64, Ordering};

/// The board's sentence; the backend renders it, so it is the specimen text, not a label.
pub const SAMPLE_TEXT: &str = "The quick brown fox jumps over the lazy dog";
/// The board's three sizes in logical pixels before the text-size ratio.
pub const SAMPLE_SIZES: [u32; 3] = [22, 15, 12];
/// Four character lines and three text lines.
pub const SPECIMEN_LINES: usize = 7;
/// The last image in an inked sheet contains the first language.
pub const FIRST_SHEET_FILES: usize = SPECIMEN_LINES + 1;
/// The first example travels with the sheet; the rest arrive in this order.
pub const EXAMPLES: [&str; 8] = [
    "preview.md",
    "preview.rb",
    "preview.rs",
    "preview.ts",
    "preview.go",
    "preview.php",
    "preview.cpp",
    "preview.java",
];
pub const MORE_EXAMPLES: usize = EXAMPLES.len() - 1;
/// Each language packs three complete snippets into equal-height rows in one PNG.
pub const CODE_ROWS: [usize; 3] = [1, 3, 9];
pub const CODE_CELLS: usize = CODE_ROWS[0] + CODE_ROWS[1] + CODE_ROWS[2];
/// Limits shared by the renderer, its cache and the GUI decoder.
pub const MAX_PNG_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_BATCH_PIXELS: usize = 8 * 1024 * 1024;
/// The page's sides, the least gap over and under it, and the gap between samples, before the ratio.
pub const SIDE: f64 = 40.;
pub const MIN_TOP: f64 = 24.;
pub const SPACING: f64 = 18.;

// One count for every font page, so an answer meant for an earlier page never carries a later page's id.
static LOOK_SEQ: AtomicU64 = AtomicU64::new(0);

pub fn next_look_id() -> u64 {
    LOOK_SEQ.fetch_add(1, Ordering::Relaxed) + 1
}

/// The pixels each sample is drawn with: the board size scaled by the text-size ratio, then by the window's pixel ratio.
pub fn physical(size_ratio: f64, pixel_ratio: f64) -> [u32; 3] {
    SAMPLE_SIZES.map(|px| ((f64::from(px) * size_ratio).round() * pixel_ratio).round() as u32)
}

/// The `fontlook` request.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub id: u64,
    pub path: String,
    pub fg: String,
    pub bg: String,
    pub sizes: [u32; 3],
    pub code_size: Option<u32>,
    pub text: &'static str,
    pub column: bool,
    pub code: bool,
    /// Both batches use the same syntax colours, in Flea's code palette order.
    pub inks: Option<[String; 6]>,
}

/// One `fontlooked` reply; `err` is diagnostic only and never drawn.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reply {
    pub id: u64,
    /// The backend's file identity for matching the two independently rendered batches.
    pub revision: Option<String>,
    pub err: Option<String>,
    pub family: String,
    pub style: String,
    pub glyphs: u64,
    pub files: Vec<String>,
}

impl Reply {
    pub fn complete_sheet(&self) -> bool {
        self.err.is_none()
            && (self.files.len() == SAMPLE_SIZES.len()
                || matches!(self.files.len(), SPECIMEN_LINES | FIRST_SHEET_FILES))
    }

    pub fn supports_examples(&self) -> bool {
        self.files.len() == FIRST_SHEET_FILES
            && self
                .revision
                .as_ref()
                .is_some_and(|revision| !revision.is_empty())
    }
}

/// The last good answer and the path it was asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub path: String,
    pub reply: Reply,
}

#[derive(Default)]
pub struct Page {
    pub active: bool,
    pub column: bool,
    pub inks: Option<[String; 6]>,
    pub code_size: Option<u32>,
    pub path: String,
    pub size: u64,
    pub look: Option<Look>,
    pub failed_path: Option<String>,
    pub pending: u64,
    asked: Option<Ask>,
    /// Asks sent, for the count tests.
    pub asks: usize,
}

impl Page {
    /// A replaced file can keep the same path. Invalidate both its in-flight ID and request key.
    pub fn reset_subject(&mut self, path: &str, size: u64) {
        self.path = path.to_owned();
        self.size = size;
        self.asked = None;
        self.look = None;
        self.failed_path = None;
        self.pending = 0;
    }

    /// The page draws only its own answer, whole: until then Quick Look draws its loading state.
    pub fn drawn(&self) -> bool {
        self.look
            .as_ref()
            .is_some_and(|look| look.path == self.path)
    }

    pub fn failed(&self) -> bool {
        self.failed_path.as_deref() == Some(self.path.as_str())
    }

    pub fn refusal(&self) -> Option<super::refusal::Refusal> {
        self.failed()
            .then_some(super::refusal::Refusal::FontUnsupported)
    }

    /// Keep the previous sheet visible while updating its colours or scale.
    pub fn ask(&mut self, fg: &str, bg: &str, sizes: [u32; 3]) -> Option<Ask> {
        if !self.active || self.path.is_empty() {
            return None;
        }
        let same = self.asked.as_ref().is_some_and(|ask| {
            ask.path == self.path
                && ask.column == self.column
                && ask.inks == self.inks
                && ask.code_size == self.code_size
                && ask.fg == fg
                && ask.bg == bg
                && ask.sizes == sizes
        });
        if same {
            return None;
        }
        self.pending = next_look_id();
        self.asks += 1;
        self.asked = Some(Ask {
            id: self.pending,
            path: self.path.clone(),
            fg: fg.into(),
            bg: bg.into(),
            sizes,
            code_size: self.code_size,
            text: SAMPLE_TEXT,
            column: self.column,
            inks: self.inks.clone(),
            code: false,
        });
        self.asked.clone()
    }

    /// Ask for examples only after the current sheet has landed. A script fallback keeps its
    /// own three specimens; programming samples would show missing glyphs in that face.
    pub fn examples(&self) -> Option<Ask> {
        let sheet = self.asked.as_ref()?;
        let look = self.look.as_ref()?;
        (self.active && self.drawn() && look.reply.id == sheet.id && look.reply.supports_examples())
            .then(|| Ask {
                id: next_look_id(),
                code: true,
                ..sheet.clone()
            })
    }

    /// One answer: read against its own request, and dropped unless it is the newest ask of this page.
    pub fn answered(&mut self, reply: Reply) -> bool {
        if reply.id == 0
            || reply.id != self.pending
            || self.asked.as_ref().is_none_or(|ask| ask.path != self.path)
        {
            return false;
        }
        self.pending = 0;
        if !reply.complete_sheet() {
            self.failed_path = Some(self.path.clone());
            self.look = None;
        } else {
            self.failed_path = None;
            self.look = Some(Look {
                path: self.path.clone(),
                reply,
            });
        }
        true
    }

    /// The page's samples could not be decoded: the font reads as refused, never half drawn.
    pub fn samples_failed(&mut self, path: &str) {
        if self.look.as_ref().is_some_and(|look| look.path == path) {
            self.failed_path = Some(path.to_string());
            self.look = None;
        }
    }

    /// "Inter · Bold · 312.0 kB · 2,548 glyphs"; a table the font lacks drops its part, and the size is always known.
    pub fn facts_line(&self, i18n: &I18n) -> String {
        self.look
            .as_ref()
            .filter(|_| self.drawn())
            .map_or_else(String::new, |look| {
                // The column already shows the file name, size and other file facts below its frame.
                if self.column {
                    let names = face_parts(&look.reply.family, &look.reply.style);
                    if names.is_empty() && look.reply.glyphs > 0 {
                        return i18n.trn("document.font_glyphs", look.reply.glyphs as i64);
                    }
                    return join_facts(i18n, names);
                }
                facts_line(
                    i18n,
                    &look.reply.family,
                    &look.reply.style,
                    self.size,
                    look.reply.glyphs,
                )
            })
    }
}

fn face_parts(family: &str, style: &str) -> Vec<String> {
    [family, style]
        .iter()
        .filter(|part| !part.is_empty())
        .map(|part| part.to_string())
        .collect()
}

pub fn facts_line(i18n: &I18n, family: &str, style: &str, bytes: u64, glyphs: u64) -> String {
    let mut parts = face_parts(family, style);
    parts.push(i18n.locale().format_size(bytes));
    if glyphs > 0 {
        parts.push(i18n.trn("document.font_glyphs", glyphs as i64));
    }
    join_facts(i18n, parts)
}

/// Facts joined pairwise through the catalog's " · " template, so a language can reorder or respace them.
pub fn join_facts(i18n: &I18n, parts: Vec<String>) -> String {
    parts
        .into_iter()
        .reduce(|line, part| i18n.tr_args("document.facts_pair", &[&line, &part]))
        .unwrap_or_default()
}

/// The page's block in a pane below the bar: its left edge and width, its top (centred, never closer than the least gap), and the gap.
pub fn layout(pane: (f64, f64), block: f64, ratio: f64) -> (f64, f64, f64, f64) {
    let x = (SIDE * ratio).round();
    let top = (MIN_TOP * ratio)
        .round()
        .max(((pane.1 - block) / 2.).round());
    (x, pane.0 - 2. * x, top, (SPACING * ratio).round())
}

#[cfg(test)]
#[path = "font_tests.rs"]
mod tests;
