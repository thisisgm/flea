//! The footer detail line's height: its text wrapped at the window width, capped at a third of the window.
use crate::state::Shell;
use gpui::{px, Context, Font, Pixels, SharedString, Window};

#[derive(Default)]
pub(in crate::window) struct DetailLayout {
    key: Option<Key>,
    height: f32,
}

#[derive(PartialEq)]
struct Key {
    text: SharedString,
    font: Font,
    size: Pixels,
    width: Pixels,
    scale: f32,
}

impl DetailLayout {
    fn height(&mut self, key: Key, window: &Window) -> f32 {
        use crate::g2::status_feedback::line::{detail_line_height, DETAIL_PAD_Y};
        if self.key.as_ref() != Some(&key) {
            let run = gpui::TextRun {
                len: key.text.len(),
                font: key.font.clone(),
                color: Default::default(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let lines: usize = window
                .text_system()
                .shape_text(key.text.clone(), key.size, &[run], Some(key.width), None)
                .map_or(1, |lines| {
                    lines
                        .iter()
                        .map(|line| line.wrap_boundaries().len() + 1)
                        .sum()
                });
            self.height =
                lines as f32 * f32::from(detail_line_height(key.size)) + 2. * DETAIL_PAD_Y;
            self.key = Some(key);
        }
        self.height
            .min(f32::from(window.viewport_size().height) / 3.)
    }
}

impl Shell {
    pub(crate) fn sync_footer_height(&mut self, window: &Window, cx: &mut Context<Self>) {
        use crate::g2::status_feedback::line::DETAIL_PAD_X;
        let detail = self.surfaces[0]
            .footer
            .as_ref()
            .map(|footer| {
                footer.read_with(cx, |footer, cx| {
                    footer
                        .message_line()
                        .read_with(cx, |line, _| line.drawn().detail.clone())
                })
            })
            .unwrap_or_default();
        let height = if detail.is_empty() {
            self.surfaces[0].detail_layout = DetailLayout::default();
            0.
        } else {
            let typeface = self.active_typeface();
            let key = Key {
                text: detail,
                font: typeface.font,
                size: typeface.caption,
                width: (window.viewport_size().width - px(2. * DETAIL_PAD_X)).max(px(1.)),
                scale: window.scale_factor(),
            };
            self.surfaces[0].detail_layout.height(key, window)
        };
        self.surfaces[0].detail_height = height;
        // The shell draws before the Jobs card, so the card clears this frame's footer.
        if let Some(overlay) = &self.overlay {
            overlay.update(cx, |overlay, _| overlay.footer_detail = height);
        }
    }
}
