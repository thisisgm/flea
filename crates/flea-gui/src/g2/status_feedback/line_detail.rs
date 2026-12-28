//! StatusBar.qml's detailView: wrapped caption text under the strip, at most a third of the window.
use super::Ink;
use crate::list::{Palette, Typeface};
use gpui::{div, prelude::*, px, App, IntoElement, Pixels, RenderOnce, SharedString, Window};

/// Row padding, Theme.spacing.rowPaddingX and rowPaddingY at body 14.
pub const DETAIL_PAD_X: f32 = 14.;
pub const DETAIL_PAD_Y: f32 = 7.;
/// A caption line, as the hero's caption draws it.
pub const DETAIL_LINE: f32 = 16.;

pub fn detail_line_height(caption: Pixels) -> Pixels {
    px(DETAIL_LINE).max((caption * (DETAIL_LINE / 12.)).round())
}

#[derive(IntoElement)]
pub struct Detail {
    pub(super) text: SharedString,
    pub(super) typeface: Typeface,
}

impl RenderOnce for Detail {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        let palette = Palette::inherited(&window.text_style(), theme);
        let ink = Ink::interim(&palette);
        let cap = window.viewport_size().height / 3.;
        #[cfg(test)]
        let observed_text = self.text.clone();
        let text = div()
            .debug_selector(|| "fb1-detail-text".into())
            .mx(px(DETAIL_PAD_X))
            .my(px(DETAIL_PAD_Y))
            .font_family(self.typeface.font.family.clone())
            .text_size(self.typeface.caption)
            .line_height(detail_line_height(self.typeface.caption))
            .text_color(ink.error)
            .child(self.text);
        #[cfg(test)]
        let text = super::super::detail_tests::typography::watch(text, observed_text, cx);
        div()
            .id("fb1-detail")
            .debug_selector(|| "fb1-detail".into())
            .w_full()
            .max_h(cap)
            .overflow_y_scroll()
            .bg(palette.background)
            .child(text)
    }
}
