//! Shared horizontal geometry and selection ink for single-line text fields.
use super::{glyphs, Line};
use crate::controls::Colors;
use gpui::{fill, px, Bounds, ContentMask, Hsla, Pixels, Window};

const CARET_ROOM: Pixels = px(3.);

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

/// Repaint just the selected pixels of the same shaped run over an opaque accent.
pub(crate) fn paint_selection(
    bounds: Bounds<Pixels>,
    colors: &Colors,
    window: &mut Window,
    draw: impl FnOnce(Hsla, &mut Window),
) {
    window.paint_quad(fill(bounds, colors.focus));
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        draw(colors.on_accent, window);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::{color, Theme};
    use flea::theme::ratio;

    #[test]
    fn selected_text_contrasts_on_field_and_save_grounds() {
        let stock = flea::jsondoc::parse(include_str!(
            "../../../../../tests/fixtures/theme-palettes.json"
        ))
        .unwrap();
        let themes = stock.get("palettes").unwrap().as_object().unwrap();
        assert_eq!(themes.len(), 23);
        let mut minima = [f64::INFINITY; 3];
        for (name, text) in themes {
            let theme = Theme::from_text(text.as_str().unwrap());
            for ground in [theme.background, theme.surface] {
                let colors = Colors::for_theme(theme, ground, theme.foreground);
                let fill = color(colors.focus).quantized();
                let ink = color(colors.on_accent).quantized();
                let focused = color(colors.field_focus).quantized();
                let extension = color(colors.control_ink).quantized();
                minima[0] = minima[0].min(ratio(fill, focused));
                minima[1] = minima[1].min(ratio(ink, fill));
                minima[2] = minima[2].min(ratio(extension, focused));
                assert_eq!((fill.a, ink.a), (1., 1.));
                assert!(ratio(ink, fill) >= 7., "{name} selected text");
                for field in [
                    ground,
                    colors.field,
                    colors.field_focus,
                    colors.field_error_focus,
                ] {
                    let base = color(field).quantized();
                    assert!(ratio(base, fill) >= 3., "{name} visible selection");
                    assert!(ratio(extension, base) >= 4.5, "{name} extension");
                    if field != colors.field_error_focus {
                        assert!(
                            ratio(color(colors.fg).quantized(), base) >= 7.,
                            "{name} plain text"
                        );
                    }
                }
            }
        }
        eprintln!("{minima:?}");
    }
}
