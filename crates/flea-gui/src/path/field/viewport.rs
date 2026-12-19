//! Shared horizontal geometry and selection ink for single-line text fields.
use super::{glyphs, Line};
use crate::palette::{color, role, BACKDROP_LIMITS, NAME_CONTRAST, SELECTION_CONTRAST_TARGET};
use flea::theme::{ensure_ratio, ratio};
use gpui::{fill, px, Bounds, Hsla, Pixels, Window};

const CARET_ROOM: Pixels = px(3.);
const WASH_ATTEMPTS: usize = 3;
const WASH_REDUCTION: f32 = 0.5;
const FALLBACK_WASH: f32 = 0.1;

impl Line {
    /// Snap the shared text and input origin to a visual glyph edge.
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
        let floor = if ratio(original, base) >= 7. {
            7.
        } else {
            NAME_CONTRAST
        };
        let target = SELECTION_CONTRAST_TARGET.max(floor + 0.05);
        let plain = ensure_ratio(original, base, target);
        for _ in 0..WASH_ATTEMPTS {
            let selected = color(wash).over(base).quantized();
            let ink = ensure_ratio(plain, selected, target);
            if ratio(ink, base) >= floor && ratio(ink, selected) >= floor {
                return Self {
                    wash,
                    ink: role(ink),
                };
            }
            wash.a *= WASH_REDUCTION;
        }
        // Move the selected ground away from the shared text ink.
        let [dark, light] = BACKDROP_LIMITS;
        let toward = if plain.luminance() < base.luminance() {
            light
        } else {
            dark
        };
        Self {
            wash: role(toward).opacity(FALLBACK_WASH),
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
    fn midtone_selection_fallback_keeps_shared_text_legible() {
        let ground = Theme::from_text("background='#787878'").background;
        let [dark, light] = BACKDROP_LIMITS;
        let black = role(dark);
        let selection = Selection::new(ground, black, black);
        let base = color(ground).quantized();
        let selected = color(selection.wash).over(base).quantized();
        let ink = color(selection.ink).quantized();
        assert_eq!(selection.wash, role(light).opacity(FALLBACK_WASH));
        assert!(ratio(ink, base) >= NAME_CONTRAST);
        assert!(ratio(ink, selected) >= NAME_CONTRAST);
    }

    #[test]
    fn selected_text_contrasts_on_field_and_save_grounds() {
        let stock = flea::jsondoc::parse(include_str!(
            "../../../../../tests/fixtures/theme-palettes.json"
        ))
        .unwrap();
        for (name, text) in stock.get("palettes").unwrap().as_object().unwrap() {
            let theme = Theme::from_text(text.as_str().unwrap());
            for ground in [theme.background, theme.surface] {
                let colors = crate::controls::Colors::for_theme(theme, ground, theme.foreground);
                for ground in [ground, colors.field, colors.field_focus] {
                    let mark = Selection::new(ground, theme.accent.opacity(0.24), colors.fg);
                    let base = color(ground).quantized();
                    let selected = color(mark.wash).over(base).quantized();
                    let ink = color(mark.ink).quantized();
                    assert_eq!(ink.a, 1.);
                    assert!(ratio(ink, selected) >= 7., "{name} selected text");
                    assert!(ratio(ink, base) >= 7., "{name} unselected text");
                    assert_ne!(base, selected, "{name} visible selection");
                }
            }
        }
    }
}
