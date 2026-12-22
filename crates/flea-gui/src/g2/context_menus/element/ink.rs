//! Menu ink roles shared by every card.
use super::super::lines::{Ink, Line};
use super::{RULE, WASH};
use crate::list::Palette;
use gpui::Hsla;

/// The roles a menu paints with, read from the pane's palette until the theme tokens land.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MenuInk {
    pub surface: Hsla,
    pub frame: Hsla,
    pub rule: Hsla,
    pub wash: Hsla,
    pub label: Hsla,
    pub accent: Hsla,
    pub muted: Hsla,
    pub disabled: Hsla,
    pub mark: Hsla,
    pub disclosure: Hsla,
    pub error: Hsla,
    pub tags: [Hsla; 7],
}

impl MenuInk {
    pub(super) fn cursor_wash(&self) -> Hsla {
        self.label.opacity(crate::controls::ROW_FOCUS)
    }

    pub(super) fn row_inks(&self, line: &Line, lifted: bool) -> (Hsla, Hsla) {
        if line.disabled {
            return (self.disabled, self.disabled);
        }
        let red = matches!(line.ink, Ink::Errored | Ink::Danger);
        let foreground = if red && lifted {
            crate::palette::on_ground(
                self.error,
                crate::palette::color(self.cursor_wash())
                    .over(crate::palette::color(self.surface))
                    .quantized(),
                5.5,
            )
        } else if red {
            self.error
        } else {
            self.label
        };
        let label = if line.busy { self.muted } else { foreground };
        let mark = if red || lifted { foreground } else { self.mark };
        (label, mark)
    }

    pub fn from_palette(palette: &Palette) -> Self {
        Self::on_surface(palette, palette.background)
    }

    pub(super) fn on_surface(palette: &Palette, surface: Hsla) -> Self {
        let frames = crate::presentation::frames::Frames::from_palette(palette, 0.);
        Self {
            surface,
            frame: frames.ink,
            rule: frames.ink.opacity(RULE),
            wash: palette.foreground.opacity(WASH),
            label: palette.foreground,
            accent: palette.controls.focus,
            muted: palette.muted,
            disabled: crate::palette::on_ground(
                palette.controls.disabled_ink,
                crate::palette::color(surface),
                3.55,
            ),
            mark: crate::palette::row_control(surface, palette.foreground, frames.ink),
            disclosure: crate::palette::row_control(
                surface,
                palette.foreground,
                palette.foreground,
            ),
            error: crate::palette::small_label(surface, palette.error_on_surface),
            tags: [palette.foreground; 7],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        g2::context_menus::glyphs,
        palette::{color, Theme},
    };
    use flea::theme::ratio;

    #[test]
    fn submenu_masks_clear_rest_and_highlight_in_both_directions() {
        let renderer = gpui::SvgRenderer::new(std::sync::Arc::new(()));
        let right = glyphs::mark("chevron-right").1;
        let left = glyphs::CHEVRON_LEFT.1;
        assert_ne!(right, left);
        let stock = flea::jsondoc::parse(include_str!(
            "../../../../../../tests/fixtures/theme-palettes.json"
        ))
        .unwrap();
        for svg in [right, left] {
            let parsed = renderer.parse_svg(svg).unwrap();
            for body in [10., 14., 20.] {
                let metrics = flea::ui_logic_context_menus::fit::Metrics::at(body);
                let side = gpui::DevicePixels(metrics.chevron as i32);
                let mask = renderer
                    .render_parsed(&parsed, gpui::SvgSize::ExactSize(gpui::size(side, side)))
                    .unwrap();
                let peak = mask
                    .as_bytes(0)
                    .unwrap()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|p| p[3])
                    .max()
                    .unwrap();
                for (name, text) in stock.get("palettes").unwrap().as_object().unwrap() {
                    let theme = Theme::from_text(text.as_str().unwrap());
                    let palette = Palette::inherited(&gpui::TextStyle::default(), theme);
                    let menu = MenuInk::on_surface(&palette, theme.surface);
                    let surface = color(menu.surface).quantized();
                    let highlight = color(menu.wash).over(surface).quantized();
                    let cursor = color(menu.cursor_wash()).over(surface).quantized();
                    for ground in [surface, highlight, cursor] {
                        let ink = color(menu.disclosure).alpha(f64::from(peak) / 255.);
                        let measured = ratio(ink.over(ground).quantized(), ground);
                        assert!(measured >= 3., "{name} {body}px peak {peak}: {measured}");
                    }
                }
            }
        }
    }
}
