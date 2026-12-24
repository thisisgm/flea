//! One strip sentence, shaped once and kept until its words, ink, size or face change.
use gpui::{Hsla, Pixels, ShapedLine, SharedString, TextRun, Window};

#[derive(Default)]
pub(super) struct Shaped {
    pub(super) key: Option<(SharedString, Hsla, Pixels, gpui::Font)>,
    pub(super) line: Option<ShapedLine>,
}

impl Shaped {
    // Reshapes only when the words, ink, size or face change, so a frame at rest shapes nothing.
    pub(super) fn get(
        &mut self,
        text: &SharedString,
        color: Hsla,
        size: Pixels,
        font: &gpui::Font,
        window: &Window,
    ) -> &ShapedLine {
        let key = (text.clone(), color, size, font.clone());
        if self.key.as_ref() != Some(&key) || self.line.is_none() {
            let run = TextRun {
                len: text.len(),
                font: font.clone(),
                color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            self.line = Some(
                window
                    .text_system()
                    .shape_line(text.clone(), size, &[run], None),
            );
            self.key = Some(key);
        }
        self.line.as_ref().expect("shaped above")
    }
}
