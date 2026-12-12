//! Shared horizontal geometry and selection ink for single-line text fields.
use super::{glyphs, Line};
use crate::palette::{color, role};
use flea::theme::{ensure_ratio, ratio};
use gpui::{fill, px, Bounds, Hsla, Pixels, Window};

const CARET_ROOM: Pixels = px(3.);

impl Line {
    /// Keep a single origin for glyphs, selection, hit testing and IME. Snap the
    /// leading clip to a visual glyph edge, independent of logical byte order.
    pub(crate) fn reveal(&mut self, caret: Pixels, width: Pixels) {
        let room = (width - CARET_ROOM).max(px(0.));
        let Some(run) = &self.run else {
            self.scroll = px(0.);
            return;
        };
        let end = (run.line().width - room).max(px(0.));
        let offset = self.scroll.min(end).max(caret - room).min(caret);
        if offset <= px(0.) {
            self.scroll = px(0.);
            return;
        }
        let first = glyphs(run)
            .map(|(_, x)| x)
            .filter(|&x| x >= offset)
            .fold(caret, |first, x| first.min(x));
        self.scroll = first;
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Selection {
    pub wash: Hsla,
    pub ink: Hsla,
}

impl Selection {
    /// One text run spans both the selected range and the field.
    pub fn new(ground: Hsla, mut wash: Hsla, text: Hsla) -> Self {
        let base = color(ground).quantized();
        let original = color(text).alpha(1.).quantized();
        let plain = ensure_ratio(original, base, 4.65);
        for _ in 0..3 {
            let selected = color(wash).over(base).quantized();
            let ink = ensure_ratio(plain, selected, 4.65);
            if ratio(ink, base) >= 4.5 {
                return Self {
                    wash,
                    ink: role(ink),
                };
            }
            wash.a *= 0.5;
        }
        // Opposite contrast polarities on an unusual mid-tone theme.
        Self {
            wash: role(plain).opacity(0.1),
            ink: role(plain),
        }
    }

    pub fn paint(self, bounds: Bounds<Pixels>, window: &mut Window) {
        window.paint_quad(fill(bounds, self.wash));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::Theme;

    #[test]
    fn selected_text_contrasts_on_field_and_save_grounds() {
        let stock = flea::jsondoc::parse(include_str!(
            "../../../../../tests/fixtures/theme-palettes.json"
        ))
        .unwrap();
        for (name, text) in stock.get("palettes").unwrap().as_object().unwrap() {
            let theme = Theme::from_text(text.as_str().unwrap());
            for ground in [theme.background, theme.surface] {
                let mark = Selection::new(ground, theme.accent.opacity(0.24), theme.foreground);
                let base = color(ground).quantized();
                let selected = color(mark.wash).over(base).quantized();
                let ink = color(mark.ink).quantized();
                assert_eq!(ink.a, 1.);
                assert!(ratio(ink, selected) >= 4.5, "{name} selected text");
                assert!(ratio(ink, base) >= 4.5, "{name} unselected text");
                assert_ne!(base, selected, "{name} visible selection");
            }
        }
    }
}
