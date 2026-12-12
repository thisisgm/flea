//! Shared horizontal geometry and selection ink for single-line text fields.
use super::{glyphs, Line};
use crate::palette::{color, role};
use flea::theme::{ensure_ratio, ratio};
use gpui::{fill, point, px, size, Bounds, Hsla, Pixels, Window};

// Three two-pixel dots with space before the first complete glyph.
const GUTTER: Pixels = px(14.);
const CARET_ROOM: Pixels = px(3.);

fn gutter(width: Pixels) -> Pixels {
    if width >= GUTTER * 2. {
        GUTTER
    } else {
        px(0.)
    }
}

impl Line {
    /// Keep a single origin for glyphs, selection, hit testing and IME. Snap the
    /// leading clip to a visual glyph edge, independent of logical byte order.
    pub(crate) fn reveal(&mut self, caret: Pixels, width: Pixels) {
        let room = (width - CARET_ROOM).max(px(0.));
        let gap = gutter(width);
        let Some(run) = &self.run else {
            self.scroll = px(0.);
            return;
        };
        let end = (run.line().width - room).max(px(0.));
        let offset = self.scroll.min(end).max(caret - room).min(caret - gap);
        if offset <= px(0.) {
            self.scroll = px(0.);
            return;
        }
        let first = glyphs(run)
            .map(|(_, x)| x)
            .filter(|&x| x >= offset + gap)
            .fold(caret, |first, x| first.min(x));
        self.scroll = first - gap;
    }
}

/// The dots are decoration. They never enter the shaped line or its byte offsets.
pub(crate) fn text_clip(
    mut band: Bounds<Pixels>,
    scroll: Pixels,
    ink: Hsla,
    window: &mut Window,
) -> Bounds<Pixels> {
    let gap = gutter(band.size.width);
    if scroll > px(0.) && gap > px(0.) {
        for x in [1., 5., 9.] {
            let at = point(band.left() + px(x), band.center().y - px(1.));
            window.paint_quad(fill(Bounds::new(at, size(px(2.), px(2.))), ink));
        }
        band.origin.x += gap;
        band.size.width -= gap;
    }
    band
}

#[derive(Clone, Copy)]
pub(crate) struct Selection {
    pub wash: Hsla,
    pub ink: Hsla,
}

impl Selection {
    /// Keep the theme wash when possible. The same opaque ink draws the text
    /// and the range edge, so both must read on either side of the boundary.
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
            wash: wash.opacity(0.),
            ink: role(plain),
        }
    }

    pub fn paint(self, bounds: Bounds<Pixels>, window: &mut Window) {
        window.paint_quad(fill(bounds, self.wash));
        self.edge(bounds, window);
    }

    pub fn edge(self, bounds: Bounds<Pixels>, window: &mut Window) {
        let at = point(bounds.left(), bounds.bottom() - px(1.));
        window.paint_quad(fill(
            Bounds::new(at, size(bounds.size.width, px(1.))),
            self.ink,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::Theme;

    #[test]
    fn selected_text_and_its_edge_contrast_on_field_and_save_grounds() {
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
                assert!(ratio(ink, base) >= 3., "{name} selection edge");
            }
        }
    }
}
