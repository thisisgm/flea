//! One selection recipe per frame. The cursor edge and the file marks keep their own roles.
use super::{color, role, BACKDROP_LIMITS, NAME_CONTRAST};
use crate::{list, window::glass::producers};
use flea::theme::{ensure_ratio, ratio};
use gpui::{App, Hsla, Window};

// Leave room for device-channel rounding when translucent quads blend.
const TARGET: f64 = NAME_CONTRAST + 0.1;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Selection {
    pub fill: Hsla,
    pub ink: Hsla,
    pub matched: Hsla,
}

impl Selection {
    pub fn new(foreground: Hsla, accent: Hsla) -> Self {
        Self {
            fill: foreground.opacity(list::MARK_FILL),
            ink: foreground,
            matched: accent.opacity(list::MATCH_WASH),
        }
    }

    pub fn for_window(mut self, background: Hsla, window: &Window, cx: &App) -> Self {
        let plane = producers::color(producers::Producer::Listing, background, window, cx);
        self.fill = producers::marked_wash(self.fill, window, cx);
        self.ink = producers::text_ink(self.ink, window, cx);
        let key = (self, plane);
        if let Some((seen, selection)) = LAST.get() {
            if seen == key {
                return selection;
            }
        }
        let selection = self.resolve(plane);
        LAST.set(Some((key, selection)));
        selection
    }

    fn resolve(mut self, mut plane: Hsla) -> Self {
        let base = color(plane);
        let fill = color(self.fill);
        // Include both endpoints even for manually lowered opacity and unblurred windows.
        let [black, white] = BACKDROP_LIMITS;
        let grounds =
            BACKDROP_LIMITS.map(|backdrop| fill.over(base.over(backdrop).quantized()).quantized());
        let original = color(self.ink).alpha(1.).quantized();
        let [dark, light] = grounds;
        let limiting = if original.luminance() > light.luminance() {
            light
        } else {
            dark
        };
        let ink = ensure_ratio(original, limiting, TARGET);
        if plane.a < 1.
            && (grounds.iter().any(|&ground| ratio(ink, ground) < TARGET)
                || (dark.luminance()..=light.luminance()).contains(&ink.luminance()))
        {
            // The lifted ink cannot cover this range. Flatten only the selected plate.
            self.fill = role(fill.over(base).quantized());
            plane.a = 1.;
            return self.resolve(plane);
        }
        if ink != original || self.ink.a != 1. {
            self.ink = role(ink);
        }
        // A search hit can add a second wash over the selected name. Reverse the
        // wash toward the contrasting endpoint when the accent would obscure it.
        if grounds
            .iter()
            .any(|&ground| ratio(ink, color(self.matched).over(ground).quantized()) < TARGET)
        {
            let toward = if ink.luminance() > light.luminance() {
                black
            } else {
                white
            };
            self.matched = role(toward).opacity(list::MATCH_WASH);
        }
        self
    }
}

type Cached = ((Selection, Hsla), Selection);
thread_local! {
    static LAST: std::cell::Cell<Option<Cached>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
#[path = "selection_tests.rs"]
mod tests;
