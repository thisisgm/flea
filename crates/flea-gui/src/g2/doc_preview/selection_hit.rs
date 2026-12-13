use super::{Position, Selection, Span};
use gpui::{px, Pixels, Point};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

impl Selection {
    fn nearest(&self, at: Point<Pixels>) -> Option<&Span> {
        self.spans
            .iter()
            .filter(|span| span.clip.size.width > px(0.) && span.clip.size.height > px(0.))
            .min_by(|a, b| {
                let distance = |s: &Span| {
                    let dy =
                        (s.clip.top() - at.y).max(px(0.)) + (at.y - s.clip.bottom()).max(px(0.));
                    let dx =
                        (s.clip.left() - at.x).max(px(0.)) + (at.x - s.clip.right()).max(px(0.));
                    (f32::from(dy), f32::from(dx))
                };
                distance(a)
                    .partial_cmp(&distance(b))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    }

    pub fn hit(&self, at: Point<Pixels>) -> Option<Position> {
        let span = self.nearest(at)?;
        let byte = span
            .line
            .closest_index_for_x(
                at.x.clamp(span.clip.left(), span.clip.right()) - span.bounds.left(),
            )
            .min(span.len);
        Some(Position {
            chunk: span.chunk,
            byte: if byte == span.len || at.x >= span.clip.right() {
                span.end_byte.unwrap_or(span.start + byte)
            } else {
                span.start + byte
            },
        })
    }

    /// GTK's text view: a double-click takes the word under the pointer, and nothing on blank space or past a line's end.
    pub(super) fn word_under(&self, at: Point<Pixels>, hit: Position) -> Range<Position> {
        let under = self
            .nearest(at)
            .filter(|span| span.clip.contains(&at))
            .and_then(|span| {
                let x = at.x - span.bounds.left();
                let byte = span.line.index_for_x(x)?.min(span.len);
                Some(Position {
                    chunk: span.chunk,
                    byte: span.start + byte,
                })
            });
        let Some(at) = under else {
            return hit..hit;
        };
        let blank = self.chunk(at.chunk).is_none_or(|chunk| {
            chunk
                .text()
                .get(at.byte..)
                .and_then(|rest| rest.chars().next())
                .is_none_or(char::is_whitespace)
        });
        if blank {
            return hit..hit;
        }
        self.word(at)
    }

    pub(in crate::g2::doc_preview) fn word(&self, hit: Position) -> Range<Position> {
        let Some(chunk) = self.chunk(hit.chunk) else {
            return hit..hit;
        };
        let at = hit.byte.min(chunk.text().len().saturating_sub(1));
        let word = chunk
            .text()
            .split_word_bound_indices()
            .find(|(i, word)| *i <= at && at < i + word.len());
        let (start, end) = word.map_or((hit.byte, hit.byte), |(i, w)| (i, i + w.len()));
        Position { byte: start, ..hit }..Position { byte: end, ..hit }
    }
}

#[gpui::test]
fn r2_elided_span_maps_its_line_end_to_full_source(cx: &mut gpui::TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| gpui::Empty);
    cx.update(|window, _| {
        let run = gpui::TextRun {
            len: 4,
            font: gpui::font("monospace"),
            color: gpui::Hsla::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window
            .text_system()
            .layout_line("kept", px(14.), &[run], None);
        let bounds =
            gpui::Bounds::new(gpui::point(px(0.), px(0.)), gpui::size(line.width, px(20.)));
        let clip = gpui::Bounds::new(bounds.origin, gpui::size(line.width / 2., px(20.)));
        assert!(line.closest_index_for_x(clip.right()) < line.len);
        let mut selection = Selection::default();
        selection.spans.push(Span {
            chunk: 3,
            start: 8,
            len: line.len,
            bounds,
            clip,
            reach: bounds.right(),
            line,
            end_byte: Some(50),
        });
        assert_eq!(
            selection.hit(bounds.origin),
            Some(Position { chunk: 3, byte: 8 })
        );
        assert_eq!(
            selection.hit(clip.bottom_right()),
            Some(Position { chunk: 3, byte: 50 })
        );
    });
}
