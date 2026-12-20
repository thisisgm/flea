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
    companion: Option<Font>,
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
struct Prefixes(Vec<(usize, Option<f32>)>);

impl Prefixes {
    fn fitting(&mut self, text: &str, room: f32, full: f32, width: impl Fn(&str) -> f32) -> usize {
        if room <= 0. {
            return 0;
        }
        if full <= room {
            return text.len();
        }
        if self.0.is_empty() {
            self.0 = text
                .char_indices()
                .skip(1)
                .map(|(byte, _)| (byte, None))
                .collect();
        }
        let mut lo = 0;
        let mut hi = self.0.len();
        // The search measures both sides of the final cut, including when shaping contracts a prefix.
        while lo < hi {
            let mid = lo + (hi - lo - 1) / 2;
            let (end, measured) = &mut self.0[mid];
            if *measured.get_or_insert_with(|| width(&text[..*end])) <= room {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo.checked_sub(1).map_or(0, |index| self.0[index].0)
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
        self.get_with_width(text, size, width, tracking, (&face.font, None), window)
    }

    pub fn place_label(
        &mut self,
        text: &str,
        width: f32,
        (face, semibold): (&Typeface, &Font),
        current: bool,
        window: &Window,
    ) -> Rc<Prepared> {
        let fonts = if current {
            (semibold, Some(&face.font))
        } else {
            (&face.font, Some(semibold))
        };
        self.get_with_width(text, face.body, width, 0., fonts, window)
    }

    fn get_with_width(
        &mut self,
        text: &str,
        size: Pixels,
        width: f32,
        tracking: f32,
        (draw_font, companion): (&Font, Option<&Font>),
        window: &Window,
    ) -> Rc<Prepared> {
        self.clock += 1;
        let font = Face {
            font: draw_font.clone(),
            companion: companion.cloned(),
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
        let measure = |value: &str, run: &GlyphRun| {
            let advance = run.line().width;
            companion.map_or(advance, |font| {
                advance.max(shape(value, size, font, window).line().width)
            })
        };
        let full = shape(text, size, draw_font, window);
        let full_width = f32::from(measure(text, &full));
        let mut visible = text.to_owned();
        if full_width > width {
            let ellipsis = "\u{2026}";
            let ellipsis_width = measure(ellipsis, &shape(ellipsis, size, draw_font, window));
            let room = (width - f32::from(ellipsis_width)).max(0.);
            let widths = self.prefixes.entry(font).or_default();
            if !widths.contains_key(text) {
                widths.insert(text.to_owned(), Prefixes::default());
                self.prefix_count += 1;
            }
            let cut = widths.get_mut(text).map_or(0, |prefixes| {
                prefixes.fitting(text, room, full_width, |prefix| {
                    f32::from(measure(prefix, &shape(prefix, size, draw_font, window)))
                })
            });
            visible = format!("{}…", &text[..cut]);
        }
        let line = full.line();
        let mut prepared = Prepared {
            width: full_width,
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
                let run = shape(&ch.to_string(), size, draw_font, window);
                let advance = f32::from(run.line().width);
                prepared.runs.push((x, run));
                x += advance + tracking;
            }
            prepared.width = (x - tracking).max(0.);
        } else {
            prepared
                .runs
                .push((0., shape(&visible, size, draw_font, window)));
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
            let mut ages: Vec<_> = self
                .entries
                .values()
                .flat_map(|group| group.values())
                .map(|entry| entry.used)
                .collect();
            let (_, oldest, _) = ages.select_nth_unstable(self.len - capacity - 1);
            let oldest = *oldest;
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
    assert_eq!(prefixes.fitting("abcd", 10., 16., width), 1);
    assert_eq!(samples.get(), 2);
    assert_eq!(prefixes.fitting("abcd", 6., 16., width), 1);
    assert_eq!(samples.get(), 2);
    assert_eq!(prefixes.fitting("abcd", 12., 16., width), 3);
    assert_eq!(samples.get(), 3);
}

#[test]
fn smooth_rail_elision_searches_cold_long_labels() {
    let mut prefixes = Prefixes::default();
    let text = "a".repeat(256);
    let samples = std::cell::Cell::new(0);
    let width = |prefix: &str| {
        samples.set(samples.get() + 1);
        prefix.len() as f32
    };
    assert_eq!(prefixes.fitting(&text, 0., 256., width), 0);
    assert_eq!(prefixes.fitting(&text, 256., 256., width), 256);
    assert_eq!(samples.get(), 0);
    assert_eq!(prefixes.fitting(&text, 127., 256., width), 127);
    assert!(samples.get() <= 12, "measured {} prefixes", samples.get());
}

#[gpui::test]
fn smooth_rail_bound_keeps_the_most_recent_distinct_entries(cx: &mut gpui::TestAppContext) {
    let (_, cx) = crate::window::dispatch::test_shell::open_root_with(cx, r#""view":"list""#, None);
    cx.update(|window, cx| {
        let face = Typeface::for_window(window, cx);
        let mut cache = Cache::default();
        let get = |cache: &mut Cache, text| cache.get(text, px(12.), 200., 0., &face, window);
        let old = get(&mut cache, "old");
        let middle = get(&mut cache, "middle");
        let hot = get(&mut cache, "hot");
        for _ in 0..10 {
            assert!(Rc::ptr_eq(&get(&mut cache, "hot"), &hot));
        }
        cache.bound(2);
        assert_eq!(cache.len, 2);
        assert!(Rc::ptr_eq(&get(&mut cache, "middle"), &middle));
        assert!(Rc::ptr_eq(&get(&mut cache, "hot"), &hot));
        assert!(!Rc::ptr_eq(&get(&mut cache, "old"), &old));
        cache.bound(0);
        assert!(cache.entries.is_empty());
        assert_eq!(cache.len, 0);
    });
}

#[gpui::test]
fn current_place_and_idle_label_reserve_the_same_width_and_elision(cx: &mut gpui::TestAppContext) {
    let (_, cx) = crate::window::dispatch::test_shell::open_root_with(cx, r#""view":"list""#, None);
    cx.update(|window, cx| {
        let face = Typeface::for_window(window, cx);
        let mut semibold = face.font.clone();
        semibold.weight = gpui::FontWeight::SEMIBOLD;
        let mut cache = Cache::default();
        let label = "An unusually long sidebar label that cannot fit";
        for width in [60., 90., 120.] {
            let idle = cache.place_label(label, width, (&face, &semibold), false, window);
            let current = cache.place_label(label, width, (&face, &semibold), true, window);
            assert!(idle.width > width);
            assert_eq!(idle.width, current.width);
            assert_eq!(idle.runs[0].1.line().len, current.runs[0].1.line().len);
        }
    });
}
