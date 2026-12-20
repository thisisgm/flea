//! Fit menu captions and labels to the space the painter will clip them to.
use super::{shape, Built, Caption, Env, Line, Shaped};
use crate::g2::doc_preview::code::shape::{elided, Elide};
use crate::g2::network_shares::nearby;
use flea::ui_logic_context_menus::Entry;
use gpui::{px, Window};

impl Built {
    pub(super) fn fit_labels(&mut self, entries: &[Entry], width: f32, env: &Env, window: &Window) {
        for (entry, line) in entries.iter().zip(&mut self.lines) {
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
            if line.hint_wrap
                && let Some(word) = &line.word
            {
                let label = line.label.as_ref().map_or(0., Shaped::width);
                let minimum = Line::wrapped_minimum(label, line.chevron, self.metrics);
                line.wrapped = Some(Caption::new(word, (width - minimum).max(0.), env, window));
            }
            let Some(label) = &line.label else { continue };
            // The painter's row is the card less its two frame pixels.
            let width = width - 2.;
            let mut room = line.label_room(width);
            if label.width() <= room {
                continue;
            }
            let prefix = entry
                .label_prefix_len
                .and_then(|len| label.text.get(..len))
                .map(|text| shape(text.to_owned(), env.typeface.body, env.typeface, window));
            if let Some(prefix) = &prefix
                && prefix.width() > room
            {
                line.word = None;
                line.wrapped = None;
                line.hint_square = false;
                room = line.label_room(width);
                line.disabled |= prefix.width() > room;
                if label.width() <= room {
                    continue;
                }
            }
            let (text, run, _) = elided(
                window,
                &label.text,
                &env.typeface.font,
                env.typeface.body,
                px(room),
                Elide::End,
            );
            // At the width limit the code can fit even when the ellipsis cannot.
            line.elided = Some(match prefix {
                Some(prefix)
                    if prefix.width() <= room
                        && (!text.starts_with(&prefix.text)
                            || f32::from(run.line().width) > room) =>
                {
                    prefix
                }
                _ => Shaped { text, run },
            });
        }
    }
}
