//! Width-based elision in logical text order.
use super::glyphs;
use gpui::{Font, GlyphRun, Pixels, Window};
use unicode_segmentation::UnicodeSegmentation;

/// Keep the start of a long label, or both ends for an archive name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Elide {
    End,
    Middle,
}

/// Fit the text to its width while shaping only the spans near the ellipsis.
pub fn elided(
    window: &Window,
    text: &str,
    font: &Font,
    size: Pixels,
    width: Pixels,
    elide: Elide,
) -> (String, GlyphRun, Option<(usize, usize)>) {
    // Probe an initial width from the font size, then grow until the text exceeds the budget.
    let guess = (f32::from(width) / (f32::from(size) * 0.25).max(1.)).ceil() as usize + 1;
    let (end, head) = grown(guess, |chars| {
        let end = text
            .grapheme_indices(true)
            .nth(chars)
            .map_or(text.len(), |(at, _)| at);
        let run = glyphs(window, &text[..end], font, size);
        let done = end == text.len() || run.line().width > width;
        (end, run, done)
    });
    if end == text.len() && head.line().width <= width {
        return (text.to_owned(), head, None);
    }
    let ellipsis = glyphs(window, "\u{2026}", font, size).line().width;
    let room = (width - ellipsis).max(Pixels::ZERO);
    let head_room = if elide == Elide::Middle {
        room / 2.
    } else {
        room
    };
    let cut = logical_cut(&text[..end], head_room, false, |part| {
        glyphs(window, part, font, size).line().width
    });
    let (kept, middle) = match elide {
        Elide::End => (format!("{}\u{2026}", &text[..cut]), None),
        Elide::Middle => {
            let (start, _) = grown(guess, |chars| {
                let start = text
                    .grapheme_indices(true)
                    .rev()
                    .nth(chars)
                    .map_or(0, |(at, _)| at);
                let run = glyphs(window, &text[start..], font, size);
                let done = start <= cut || run.line().width > head_room;
                (start, run, done)
            });
            let start = start.max(cut);
            let from = start
                + logical_cut(&text[start..], head_room, true, |part| {
                    glyphs(window, part, font, size).line().width
                });
            let shown = format!("{}\u{2026}{}", &text[..cut], &text[from..]);
            (shown, Some((cut, from)))
        }
    };
    let run = glyphs(window, &kept, font, size);
    (kept, run, middle)
}

// Search logical grapheme boundaries because visual x coordinates can run in either direction.
fn logical_cut(text: &str, room: Pixels, suffix: bool, measure: impl Fn(&str) -> Pixels) -> usize {
    let cuts: Vec<_> = text
        .grapheme_indices(true)
        .map(|(at, _)| at)
        .chain(std::iter::once(text.len()))
        .collect();
    let last = cuts.len() - 1;
    let index = |count| cuts[if suffix { last - count } else { count }];
    let mut low = 0;
    let mut high = last;
    while low < high {
        let mid = low + (high - low).div_ceil(2);
        let at = index(mid);
        let part = if suffix { &text[at..] } else { &text[..at] };
        if measure(part) <= room {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    index(low)
}

// Shapes a growing piece of a text, doubling its characters until `shape` says it is done.
fn grown(mut chars: usize, shape: impl Fn(usize) -> (usize, GlyphRun, bool)) -> (usize, GlyphRun) {
    loop {
        let (at, run, done) = shape(chars);
        if done {
            return (at, run);
        }
        chars = chars.saturating_mul(2);
    }
}

#[gpui::test]
fn rtl_elision_keeps_logical_prefix_and_suffix(cx: &mut gpui::TestAppContext) {
    let text = concat!(
        "\u{05e9}\u{05b8}\u{05dc}\u{05d5}\u{05dd} report ",
        "\u{05e2}\u{05d1}\u{05e8}\u{05d9}\u{05ea}",
    );
    let font = gpui::font("Sans");
    let size = gpui::px(16.);
    let mut window = cx.add_empty_window();
    window.update(|window, _| {
        let width = |part: &str| glyphs(window, part, &font, size).line().width;
        let room = width(text) * 0.7;
        let budget = room - width("\u{2026}");
        let boundaries = || text.grapheme_indices(true).map(|(at, _)| at);
        let prefix = |limit| {
            boundaries()
                .rfind(|&end| width(&text[..end]) <= limit)
                .unwrap()
        };

        let (head, run, _) = elided(window, text, &font, size, room, Elide::End);
        let end = prefix(budget);
        assert!(end > 0);
        assert_eq!(head.strip_suffix('\u{2026}'), Some(&text[..end]));
        assert!(run.line().width <= room);

        let (middle, run, offsets) = elided(window, text, &font, size, room, Elide::Middle);
        let half = budget / 2.;
        let cut = prefix(half);
        let from = boundaries().find(|&at| width(&text[at..]) <= half).unwrap();
        assert!(0 < cut && cut < from && from < text.len());
        assert_eq!(offsets, Some((cut, from)));
        assert_eq!(
            middle.split_once('\u{2026}'),
            Some((&text[..cut], &text[from..]))
        );
        assert!(run.line().width <= room);
    });
}
