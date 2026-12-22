//! Tab drawing metrics and cached captions for the visible strip.
use super::{Frame, HEIGHT, PAD_X};
use crate::controls::HIT_MIN;
use crate::list::{Palette, Typeface};
use gpui::{
    fill, point, px, relative, size, App, Bounds, CursorStyle, Element, ElementId, GlobalElementId,
    GlyphRun, Hitbox, HitboxBehavior, Hsla, InspectorElementId, LayoutId, Pixels, SharedString,
    Style, TextRun, TransformationMatrix, Window,
};
use std::{cell::RefCell, rc::Rc};

const LABEL_X: f32 = 14.;
const MARK: f32 = 16.;
const SEPARATOR_HEIGHT: f32 = 12.;
const HAIR: f32 = 0.12;
// The keyboard frame lies inside a tab's box, clear of the rule and separator.
const FRAME_INSET: f32 = 3.;
// The tab a drag holds draws ghosted, at the shipped disabled opacity.
const GHOST: f32 = 0.55;

const X_MARK: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="square" stroke-linejoin="miter"><path d="M6 6l12 12 M18 6 6 18"/></svg>"#;

// Keep the fixed close and New tab targets while scaling the ink within them.
#[derive(Clone, Copy)]
struct Band {
    body: Pixels,
    inset: f32,
    mark: Pixels,
    separator: Pixels,
}

impl Band {
    fn new(height: Pixels) -> Self {
        let scale = f32::from(height) / HEIGHT;
        Self {
            body: height - px(1.),
            inset: (LABEL_X * scale).round(),
            mark: px((MARK * scale).round().min(HIT_MIN)),
            separator: px((SEPARATOR_HEIGHT * scale).round()),
        }
    }

    fn mark_at(self, center: Pixels, top: Pixels) -> Bounds<Pixels> {
        Bounds::new(
            point(center - self.mark / 2., top + (self.body - self.mark) / 2.),
            size(self.mark, self.mark),
        )
    }

    fn focus(self, left: Pixels, top: Pixels, width: Pixels, window: &Window) -> Bounds<Pixels> {
        let edge = left + px(FRAME_INSET);
        let x = window.pixel_snap(edge);
        let right = window.pixel_snap(edge + px(crate::controls::EDGE));
        Bounds::new(
            point(x, top + px(FRAME_INSET)),
            size(
                (right - x).min(width - px(2. * FRAME_INSET)),
                self.body - px(2. * FRAME_INSET),
            ),
        )
    }

    // Snap both square-capped plus strokes to keep a solid core at small sizes.
    fn plus(self, left: Pixels, top: Pixels, ink: Hsla, window: &mut Window) {
        let center = point(left + px(HIT_MIN / 2.), top + self.body / 2.);
        let arm = window.pixel_snap(self.mark * (7. / 24.));
        let stroke = window
            .pixel_snap(self.mark * (2. / 24.))
            .max(px(1. / window.scale_factor()));
        let length = stroke + arm * 2.;
        for (w, h) in [(length, stroke), (stroke, length)] {
            let origin = point(
                window.pixel_snap(center.x - w / 2.),
                window.pixel_snap(center.y - h / 2.),
            );
            window.paint_quad(fill(Bounds::new(origin, size(w, h)), ink));
        }
    }
}

// Shaped labels kept across frames, each already elided to its tab; nine tabs bound it.
pub struct Labels {
    pub typeface: Typeface,
    entries: Vec<(SharedString, (u32, bool), GlyphRun)>,
    drawn: Vec<usize>,
    pub misses: u64,
}

impl Labels {
    pub fn new(typeface: Typeface) -> Self {
        Self {
            typeface,
            entries: Vec::new(),
            drawn: Vec::new(),
            misses: 0,
        }
    }

    pub fn invalidate(&mut self) {
        self.entries.clear();
    }

    fn shape(&self, text: &str, current: bool, window: &Window) -> GlyphRun {
        let mut font = self.typeface.font.clone();
        if current {
            font.weight = gpui::FontWeight::SEMIBOLD;
        }
        let run = TextRun {
            len: text.len(),
            font,
            color: Hsla::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        GlyphRun::new(
            window
                .text_system()
                .layout_line(text, self.typeface.caption, &[run], None),
        )
    }

    // Right elision, the shipped label's own: the longest prefix that fits beside its ellipsis.
    pub(crate) fn elided(
        &self,
        label: &str,
        room: f32,
        current: bool,
        window: &Window,
    ) -> GlyphRun {
        let clean = crate::row::filename::strip_bidi_controls(label);
        let label = clean.as_ref();
        if crate::row::filename::is_rtl(label) {
            return crate::row::filename::fit_with(
                label,
                gpui::px(room),
                |text| self.shape(text, current, window),
                |cells| crate::row::right_elide(label, cells),
            )
            .1;
        }
        let whole = self.shape(label, current, window);
        if f32::from(whole.line().width) <= room {
            return whole;
        }
        // ends[k - 1] is where the first k characters end.
        let ends: Vec<usize> = label
            .char_indices()
            .map(|(at, _)| at)
            .skip(1)
            .chain([label.len()])
            .collect();
        let (mut low, mut high) = (0, ends.len().saturating_sub(1));
        let mut best = self.shape("\u{2026}", current, window);
        while low < high {
            let mid = (low + high).div_ceil(2);
            let run = self.shape(
                &format!("{}\u{2026}", &label[..ends[mid - 1]]),
                current,
                window,
            );
            if f32::from(run.line().width) <= room {
                best = run;
                low = mid;
            } else {
                high = mid - 1;
            }
        }
        best
    }

    fn prepare(&mut self, frame: &Frame, inset: f32, window: &Window) {
        let room = (frame.tab_width - inset - HIT_MIN).max(0.);
        let key = room.round() as u32;
        // Over its bound the cache keeps only this frame's own labels, so nothing drawn is ever evicted.
        if self.entries.len() + frame.labels.len() > 2 * crate::tabs::state::MAX {
            self.entries
                .retain(|(text, (width, _), _)| *width == key && frame.labels.contains(text));
        }
        self.drawn.clear();
        for (index, label) in frame.labels.iter().enumerate() {
            let key = (key, index == frame.current);
            let found = self
                .entries
                .iter()
                .position(|(text, width, _)| *width == key && text == label);
            let at = match found {
                Some(at) => at,
                None => {
                    self.misses += 1;
                    let run = self.elided(label, room, key.1, window);
                    self.entries.push((label.clone(), key, run));
                    self.entries.len() - 1
                }
            };
            self.drawn.push(at);
        }
    }
}

pub struct StripElement {
    frame: Frame,
    labels: Rc<RefCell<Labels>>,
    feedback: Option<Rc<RefCell<crate::tabs::held::StripFrames>>>,
    controls: Option<crate::tabs::accessibility::Controls>,
}

#[path = "bar_feedback.rs"]
mod feedback;

#[path = "bar_element.rs"]
mod element;
