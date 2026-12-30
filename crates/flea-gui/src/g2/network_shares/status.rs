//! Keep the two-line refusal above the actions when the form scrolls.
use super::{
    drawing::{Drawn, Rect, HEIGHT},
    geometry::button_top,
    view::NetworkView,
};
use gpui::{px, IndentAdjustment, LineFragment, SharedString, TextRun, TruncateFrom, Window};

/// Two 18px rows at y 544 and 562, then 22px of air above the buttons: the card grows 39px, from 610 to 649.
const STATUS_GROWTH: f32 = 39.;
/// Remember password's 30px row; the hint's 12px gap splits into 6px on each side of it.
const REMEMBER_GROWTH: f32 = 30.;

impl Drawn {
    pub(super) fn layout_status(&mut self, view: &NetworkView, window: &Window) {
        let (Some(key), Some(card)) = (view.model.status, self.card) else {
            return;
        };
        let text = view.catalog.tr_args(key, &[&view.model.detail]);
        // The sign-in invitation is not a failure: muted, with no alert mark, from the fields' own left edge.
        let invited = key == super::mount::GUEST_EMPTY;
        let (x, ink) = if invited {
            (17., view.palette.controls.muted)
        } else {
            (38., view.palette.error_on_surface)
        };
        let s = view.scale;
        let x = x * s;
        let width = px((card.w - 17. * s - x).max(0.));
        let top = self.status_y.unwrap_or((544. + view.remember_growth()) * s);
        let font = window.text_style().font();
        let lines = status_lines(&text, font, px(12. * s), width, ink, window);
        for (line, text) in lines.into_iter().enumerate() {
            self.label(
                &text,
                Rect {
                    x,
                    y: top + line as f32 * 18. * s,
                    w: f32::from(width),
                    h: 18. * s,
                },
                ink,
                12.,
                false,
                window,
            );
        }
    }
}

fn status_lines(
    text: &str,
    font: gpui::Font,
    size: gpui::Pixels,
    width: gpui::Pixels,
    ink: gpui::Hsla,
    window: &Window,
) -> Vec<SharedString> {
    let mut wrapper = window.text_system().line_wrapper(font.clone(), size);
    let fragments = [LineFragment::text(text)];
    let end = wrapper
        .wrap_line(&fragments, width, IndentAdjustment::NoIndent)
        .next()
        .map_or(text.len(), |boundary| boundary.ix);
    let mut lines = vec![SharedString::from(text[..end].trim_end().to_owned())];
    let rest = text[end..].trim_start();
    if !rest.is_empty() {
        let run = TextRun {
            len: rest.len(),
            font,
            color: ink,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let (rest, _) = wrapper.truncate_line(
            rest.to_owned().into(),
            width,
            "\u{2026}",
            &[run],
            TruncateFrom::End,
        );
        lines.push(rest);
    }
    lines
}

impl NetworkView {
    /// Keep the 22 px button gap when a caption and field fit above it.
    pub(super) fn pinned_status(&self, height: f32) -> Option<f32> {
        let top = button_top(height, self.scale) - (22. + 36.) * self.scale;
        (self.model.status.is_some() && top >= (61. + 19. + 30. + 3.) * self.scale).then_some(top)
    }

    pub(super) fn status_growth(&self) -> f32 {
        if self.model.status.is_some() {
            STATUS_GROWTH
        } else {
            0.
        }
    }
    pub(super) fn remember_growth(&self) -> f32 {
        if self.model.offers_remember() {
            REMEMBER_GROWTH
        } else {
            0.
        }
    }
    /// The card's height before Remember password joins it.
    pub(super) fn resting_height(&self) -> f32 {
        ((HEIGHT + self.status_growth()) * self.scale).round()
    }
    pub(super) fn content_height(&self) -> f32 {
        ((HEIGHT + self.status_growth() + self.remember_growth()) * self.scale).round()
    }
}

#[gpui::test]
fn server_status_wraps_and_truncates_in_logical_order(cx: &mut gpui::TestAppContext) {
    let mut window = cx.add_empty_window();
    window.update(|window, _| {
        let text = "\u{05e9}\u{05dc}\u{05d5}\u{05dd} 42 ".repeat(15);
        let lines = status_lines(
            &text,
            gpui::font("Sans"),
            px(12.),
            px(115.),
            gpui::Hsla::default(),
            window,
        );
        assert_eq!(lines.len(), 2);
        assert!(!lines[0].is_empty());
        let remaining = text.strip_prefix(&*lines[0]).unwrap().trim_start();
        let kept = lines[1].strip_suffix('\u{2026}').unwrap();
        assert!(!kept.is_empty() && remaining.starts_with(kept));
    });
}
