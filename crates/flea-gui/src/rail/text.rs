//! Bounded rail text preparation; paint only consumes retained glyph runs.
use crate::list::Typeface;
use foldhash::HashMap;
use gpui::{point, px, size, Bounds, Font, GlyphRun, Hsla, Pixels, TextRun, Window};
use std::rc::Rc;

pub struct Prepared {
    pub runs: Vec<(f32, GlyphRun)>,
    pub width: f32,
    pub height: f32,
    pub ascent: f32,
}

impl Prepared {
    pub fn x_for(&self, byte: usize) -> f32 {
        self.runs
            .first()
            .map_or(0., |(_, run)| f32::from(run.line().x_for_index(byte)))
    }
    pub fn index_for(&self, x: f32) -> usize {
        self.runs
            .first()
            .map_or(0, |(_, run)| run.line().closest_index_for_x(px(x)))
    }

    pub fn paint(&self, x: f32, y: f32, height: f32, ink: Hsla, window: &mut Window) {
        let baseline = y + (height - self.height) / 2. + self.ascent;
        // A tracked label is one run per letter, so it mirrors as one unit to keep its letter order.
        let drawn = self
            .runs
            .last()
            .map_or(0., |(offset, run)| offset + f32::from(run.line().width));
        let label = Bounds::new(point(px(x), px(y)), size(px(drawn), px(height)));
        window.with_unmirrored(label, |window| {
            for (offset, run) in &self.runs {
                let _ = window.paint_glyph_run(point(px(x + offset), px(baseline)), run, ink);
            }
        });
    }
}

#[derive(Clone, Eq, Hash, PartialEq)]
struct Face {
    font: Font,
    size: u32,
    scale: u32,
}

#[derive(Eq, Hash, PartialEq)]
struct Style {
    face: Face,
    width: u32,
    tracking: u32,
}

#[derive(Default)]
struct Prefixes(Vec<(usize, f32)>);

impl Prefixes {
    fn fitting(&mut self, text: &str, room: f32, width: impl Fn(&str) -> f32) -> usize {
        let (start, mut widest) = self.0.last().copied().unwrap_or_default();
        if widest <= room {
            for (byte, ch) in text[start..].char_indices() {
                let end = start + byte + ch.len_utf8();
                // Prefix widths can shrink when shaping changes a cluster. Keep the first overflow.
                widest = widest.max(width(&text[..end]));
                self.0.push((end, widest));
                if widest > room {
                    break;
                }
            }
        }
        let fit = self.0.partition_point(|&(_, width)| width <= room);
        fit.checked_sub(1).map_or(0, |index| self.0[index].0)
    }
}

struct Entry {
    prepared: Rc<Prepared>,
    used: u64,
}

#[derive(Default)]
pub struct Cache {
    entries: HashMap<Style, HashMap<String, Entry>>,
    prefixes: HashMap<Face, HashMap<String, Prefixes>>,
    prefix_count: usize,
    clock: u64,
    len: usize,
    pub misses: u64,
}

fn shape(text: &str, size: Pixels, font: &Font, window: &Window) -> GlyphRun {
    let run = TextRun {
        len: text.len(),
        font: font.clone(),
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    GlyphRun::new(window.text_system().layout_line(text, size, &[run], None))
}

impl Cache {
    pub fn get(
        &mut self,
        text: &str,
        size: Pixels,
        width: f32,
        tracking: f32,
        face: &Typeface,
        window: &Window,
    ) -> Rc<Prepared> {
        self.clock += 1;
        let font = Face {
            font: face.font.clone(),
            size: f32::from(size).to_bits(),
            scale: window.scale_factor().to_bits(),
        };
        let style = Style {
            face: font.clone(),
            width: width.to_bits(),
            tracking: tracking.to_bits(),
        };
        let entries = self.entries.entry(style).or_default();
        if let Some(entry) = entries.get_mut(text) {
            entry.used = self.clock;
            return Rc::clone(&entry.prepared);
        }
        self.misses += 1;
        let full = shape(text, size, &face.font, window);
        let mut visible = text.to_owned();
        if f32::from(full.line().width) > width {
            let ellipsis = shape("…", size, &face.font, window);
            let room = (width - f32::from(ellipsis.line().width)).max(0.);
            let widths = self.prefixes.entry(font).or_default();
            if !widths.contains_key(text) {
                widths.insert(text.to_owned(), Prefixes::default());
                self.prefix_count += 1;
            }
            let cut = widths.get_mut(text).map_or(0, |prefixes| {
                prefixes.fitting(text, room, |prefix| {
                    f32::from(shape(prefix, size, &face.font, window).line().width)
                })
            });
            visible = format!("{}…", &text[..cut]);
        }
        let line = full.line();
        let mut prepared = Prepared {
            width: f32::from(line.width),
            height: f32::from(line.ascent + line.descent),
            ascent: f32::from(line.ascent),
            runs: Vec::new(),
        };
        if tracking > 0.
            && visible
                .chars()
                .all(|c| c.is_ascii() || matches!(c as u32, 0xC0..=0x24F | 0x370..=0x52F))
        {
            let mut x = 0.;
            for ch in visible.chars() {
                let run = shape(&ch.to_string(), size, &face.font, window);
                let advance = f32::from(run.line().width);
                prepared.runs.push((x, run));
                x += advance + tracking;
            }
            prepared.width = (x - tracking).max(0.);
        } else {
            prepared
                .runs
                .push((0., shape(&visible, size, &face.font, window)));
        }
        let prepared = Rc::new(prepared);
        entries.insert(
            text.into(),
            Entry {
                prepared: Rc::clone(&prepared),
                used: self.clock,
            },
        );
        self.len += 1;
        prepared
    }

    pub fn bound(&mut self, capacity: usize) {
        if self.prefix_count > capacity {
            self.prefixes.clear();
            self.prefix_count = 0;
        }
        if self.len > capacity {
            let oldest = self.clock.saturating_sub(capacity as u64);
            self.entries.retain(|_, group| {
                let before = group.len();
                group.retain(|_, entry| entry.used > oldest);
                self.len -= before - group.len();
                !group.is_empty()
            });
        }
    }
}

#[test]
fn smooth_rail_elision_reuses_widths_and_preserves_the_first_overflow() {
    let mut prefixes = Prefixes::default();
    let samples = std::cell::Cell::new(0);
    let width = |text: &str| {
        samples.set(samples.get() + 1);
        match text {
            "a" => 5.,
            "ab" => 11.,
            "abc" => 9.,
            _ => 16.,
        }
    };
    assert_eq!(prefixes.fitting("abcd", 10., width), 1);
    assert_eq!(samples.get(), 2);
    assert_eq!(prefixes.fitting("abcd", 6., width), 1);
    assert_eq!(samples.get(), 2);
    assert_eq!(prefixes.fitting("abcd", 12., width), 3);
    assert_eq!(samples.get(), 4);
}
