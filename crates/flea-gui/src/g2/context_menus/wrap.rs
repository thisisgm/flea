//! Wrapped refusal captions prepared with the card, retaining glyph runs for every painted line.
use super::lines::{shape, Built, Env, Line, Shaped};
use crate::g2::doc_preview::code::shape::{elided, Elide};
use crate::g2::network_shares::nearby;
use flea::ui_logic_context_menus::fit::Metrics;
use gpui::{
    point, px, size, Bounds, ContentMask, Hsla, IndentAdjustment, LineFragment, Pixels, Window,
};

pub struct Caption {
    pub width: f32,
    pub lines: Vec<Shaped>,
    line_height: Pixels,
    row_height: Pixels,
    #[cfg(test)]
    painted: std::cell::Cell<Option<Bounds<Pixels>>>,
}

impl Built {
    pub(super) fn wrap(&mut self, width: f32, env: &Env, window: &Window) {
        for line in &mut self.lines {
            if line.action.starts_with(nearby::HOST)
                && let Some(word) = &line.word
            {
                let room = (width
                    - 2.
                    - 2. * self.metrics.pad_x
                    - self.metrics.slot
                    - self.metrics.gap
                    - nearby::HOST_GAP)
                    .max(0.)
                    * 0.6;
                if word.width() > room {
                    let (text, run, _) = elided(
                        window,
                        &word.text,
                        &env.typeface.font,
                        env.typeface.caption,
                        px(room),
                        Elide::End,
                    );
                    line.word = Some(Shaped { text, run });
                }
            }
            if !line.hint_wrap {
                continue;
            }
            if let Some(word) = &line.word {
                let label = line.label.as_ref().map_or(0., Shaped::width);
                let room =
                    (width - Line::wrapped_minimum(label, line.chevron, self.metrics)).max(0.);
                line.wrapped = Some(Caption::new(word, room, env, window));
            }
        }
        // The painter's row is the card less its two frame pixels; a label wider than its room ends in an ellipsis.
        for line in &mut self.lines {
            let Some(label) = &line.label else { continue };
            let room = line.label_room(width - 2.);
            line.elided = (label.width() > room).then(|| {
                let (text, run, _) = elided(
                    window,
                    &label.text,
                    &env.typeface.font,
                    env.typeface.body,
                    px(room),
                    Elide::End,
                );
                Shaped { text, run }
            });
        }
    }
}

impl Caption {
    pub fn new(word: &Shaped, room: f32, env: &Env, window: &Window) -> Self {
        let width = room.min(word.width());
        let mut lines = Vec::new();
        if width > 0. {
            let mut wrapper = window
                .text_system()
                .line_wrapper(env.typeface.font.clone(), env.typeface.caption);
            let fragments = [LineFragment::text(&word.text)];
            let mut start = 0;
            for end in wrapper
                .wrap_line(&fragments, px(width), IndentAdjustment::NoIndent)
                .map(|boundary| boundary.ix)
                .chain(std::iter::once(word.text.len()))
            {
                lines.push(shape(
                    word.text[start..end].trim().to_owned(),
                    env.typeface.caption,
                    env.typeface,
                    window,
                ));
                start = end;
            }
        }
        let layout = word.run.line();
        Self {
            width,
            lines,
            line_height: layout.ascent + layout.descent,
            row_height: px(Metrics::at(f32::from(env.typeface.body)).row as f32),
            #[cfg(test)]
            painted: std::cell::Cell::new(None),
        }
    }

    pub fn paint(&self, at: gpui::Point<Pixels>, color: Hsla, window: &mut Window) {
        let height = self.line_height * self.lines.len();
        let top = at.y + (self.row_height - height) / 2.;
        let bounds = Bounds::new(point(at.x, top), size(px(self.width), height));
        #[cfg(test)]
        self.painted.set(Some(bounds));
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for (index, line) in self.lines.iter().enumerate() {
                let x = at.x + px(self.width - line.width());
                let baseline =
                    window.pixel_snap(top + self.line_height * index + line.run.line().ascent);
                let _ = window.paint_glyph_run(point(x, baseline), &line.run, color);
            }
        });
    }

    #[cfg(test)]
    pub(super) fn painted_bounds(&self) -> Option<Bounds<Pixels>> {
        self.painted.get()
    }
}
