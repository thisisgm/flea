use super::{selectable_text::FilenameBytes, Position, Selection, Span, Unit};
use gpui::{px, Pixels, Point};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

const ELLIPSIS_BYTES: usize = '\u{2026}'.len_utf8();

impl Span {
    fn source_byte(&self, drawn: usize, filename: Option<&FilenameBytes>) -> usize {
        let source = match self.middle_elision {
            Some((cut, tail_start)) if drawn > cut => {
                if drawn < cut + ELLIPSIS_BYTES {
                    cut
                } else {
                    tail_start + (drawn - cut - ELLIPSIS_BYTES)
                }
            }
            None if drawn == self.len => return self.end_byte.unwrap_or(self.start + drawn),
            _ => drawn,
        };
        let source = filename.map_or(source, |bytes| bytes.raw(source));
        (self.start + source).min(self.end_byte.unwrap_or(usize::MAX))
    }
}

impl Selection {
    pub(in crate::g2::doc_preview) fn click_unit(
        &self,
        clicks: usize,
        hit: Position,
        word: impl FnOnce() -> Range<Position>,
    ) -> Option<(Unit, Range<Position>)> {
        match clicks {
            0 | 1 => None,
            2 => Some((Unit::Word, word())),
            _ => Some((Unit::Line, self.line(hit))),
        }
    }

    pub(in crate::g2::doc_preview) fn span_part(&self, span: &Span) -> Option<Range<usize>> {
        let filename = self.filename_bytes.as_deref();
        if filename.is_none() && span.middle_elision.is_none() {
            return self.part(span.chunk, span.start, span.len);
        }
        let end = span
            .end_byte
            .unwrap_or_else(|| span.source_byte(span.len, filename));
        let mut part = self.part(span.chunk, span.start, end - span.start)?;
        if let Some(bytes) = filename {
            part = bytes.shown(part.start)..bytes.shown(part.end);
        }
        let Some((cut, tail_start)) = span.middle_elision else {
            return (part.start < part.end).then_some(part);
        };
        let tail = |source: usize| (cut + ELLIPSIS_BYTES + (source - tail_start)).min(span.len);
        let from = if part.start <= cut {
            part.start
        } else if part.start < tail_start {
            cut
        } else {
            tail(part.start)
        };
        let to = if part.end <= cut {
            part.end
        } else if part.end <= tail_start {
            (cut + ELLIPSIS_BYTES).min(span.len)
        } else {
            tail(part.end)
        };
        (from < to).then_some(from..to)
    }

    pub(super) fn line(&self, hit: Position) -> Range<Position> {
        let Some(chunk) = self.chunk(hit.chunk) else {
            return hit..hit;
        };
        let text = chunk.text();
        if text.is_empty() {
            return hit..hit;
        }
        let mut at = text.floor_char_boundary(hit.byte.min(text.len()));
        if at == text.len() && text.ends_with('\n') {
            at -= 1;
        }
        let start = text[..at].rfind('\n').map_or(0, |nl| nl + 1);
        let mut end = text[at..].find('\n').map_or(text.len(), |off| at + off);
        if end > start && text.as_bytes()[end - 1] == b'\r' {
            end -= 1;
        }
        Position { byte: start, ..hit }..Position { byte: end, ..hit }
    }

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
        let drawn = span
            .line
            .closest_index_for_x(
                at.x.clamp(span.clip.left(), span.clip.right()) - span.bounds.left(),
            )
            .min(span.len);
        let source = || span.source_byte(drawn, self.filename_bytes.as_deref());
        let byte = if at.x >= span.clip.right() && span.middle_elision.is_none() {
            span.end_byte.unwrap_or_else(source)
        } else {
            source()
        };
        Some(Position {
            chunk: span.chunk,
            byte,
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
                if span
                    .middle_elision
                    .is_some_and(|(cut, _)| (cut..cut + ELLIPSIS_BYTES).contains(&byte))
                {
                    return None;
                }
                Some(Position {
                    chunk: span.chunk,
                    byte: span.source_byte(byte, self.filename_bytes.as_deref()),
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
    let (_, mut cx) = cx.add_window_view(|_, _| gpui::Empty);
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
            middle_elision: None,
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

#[test]
fn line_uses_unicode_boundaries_and_excludes_lf_and_crlf() {
    let mut selection = Selection::default();
    selection.chunk_text(2, "\u{e9}lan\r\n\nsecond\nlast\n".into());
    selection.chunk_text(3, String::new());
    let pos = |byte| Position { chunk: 2, byte };
    assert_eq!(selection.line(pos(1)), pos(0)..pos(5));
    assert_eq!(selection.line(pos(6)), pos(0)..pos(5));
    assert_eq!(selection.line(pos(7)), pos(7)..pos(7));
    assert_eq!(selection.line(pos(10)), pos(8)..pos(14));
    assert_eq!(selection.line(pos(usize::MAX)), pos(15)..pos(19));
    for chunk in [3, 4] {
        let hit = Position { chunk, byte: 1 };
        assert_eq!(selection.line(hit), hit..hit);
    }
}

#[gpui::test]
fn triple_click_drag_extends_by_lines_in_both_directions(cx: &mut gpui::TestAppContext) {
    let (_, mut cx) = cx.add_window_view(|_, _| gpui::Empty);
    cx.update(|window, cx| {
        let mut selection = Selection::default();
        selection.chunk_text(0, "first\nsecond\nthird".into());
        selection.chunk_text(1, "fourth\nfifth".into());
        let hit = Position { chunk: 0, byte: 8 };
        let event = gpui::MouseDownEvent {
            click_count: 3,
            ..Default::default()
        };
        let unit = selection.click_unit(event.click_count, hit, || unreachable!());
        selection.press_at(&event, hit, unit, window, cx);
        assert_eq!(selection.text().as_deref(), Some("second"));
        selection.motion_at(Position { chunk: 1, byte: 2 }, window, cx);
        assert_eq!(selection.text().as_deref(), Some("second\nthirdfourth"));
        selection.motion_at(Position { chunk: 0, byte: 1 }, window, cx);
        assert_eq!(selection.text().as_deref(), Some("first\nsecond"));
    });
}
