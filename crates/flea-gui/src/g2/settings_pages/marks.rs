//! The small drawing pieces every Settings and sheet row shares: a mark, a spaced capital heading, a washed run.
use super::{
    geometry::{Scale, CHECK},
    glyphs,
    seams::Ink,
};
use crate::leaf::{Leaf, Painted};
use flea::ui_logic_settings_pages::rows::Master;
use gpui::{
    canvas, div, fill, point, prelude::*, px, size, AnyElement, App, Bounds, ClickEvent, Div,
    FontWeight, HighlightStyle, Hsla, LayoutId, LineLayout, MouseButton, Pixels, SharedString,
    Style, StyledText, TransformationMatrix, Window,
};
use std::{ops::Range, rc::Rc};

#[cfg(test)]
#[path = "rtl_keycap_match_tests.rs"]
mod rtl_keycap_match_tests;

#[cfg(test)]
#[path = "heading_tracking_tests.rs"]
mod heading_tracking_tests;

/// A mark from the boards' path data, drawn as an alpha mask in one ink; a name no board draws keeps its slot empty.
pub fn mark(name: &str, size: f32, ink: Hsla) -> Div {
    colored_mark(name, size, move |_| ink)
}

pub(in crate::g2) fn inherited_mark(name: &str, size: f32) -> Div {
    colored_mark(name, size, |window| window.text_style().color)
}

fn colored_mark(name: &str, size: f32, ink: impl Fn(&Window) -> Hsla + 'static) -> Div {
    let slot = div().flex_none().size(px(size));
    let Some((key, data)) = glyphs::svg(name) else {
        return slot;
    };
    slot.child(
        canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                #[cfg(test)]
                let observed = key.clone();
                let ink = ink(window);
                let _painted = window.paint_svg(
                    crate::controls::snapped(bounds, window),
                    key,
                    Some(data),
                    TransformationMatrix::unit(),
                    ink,
                    cx,
                );
                #[cfg(test)]
                if _painted.is_ok() {
                    super::about_logo_gap64_tests::record(&observed, data, bounds, ink);
                    super::search_input_tests::record_search_mark(&observed, bounds, ink);
                }
            },
        )
        .size_full(),
    )
}

/// Letter spacing GPUI's text lacks: each character in its own box with the gap after it; joining scripts stay one run.
pub fn spaced(text: &str, spacing: f32) -> Div {
    washed(text, None, false, Hsla::default(), spacing)
}

fn spaceable(letter: char) -> bool {
    letter.is_ascii()
        || matches!(letter as u32, 0x00C0..=0x024F | 0x0370..=0x03FF | 0x0400..=0x04FF | 0x1E00..=0x1FFF)
}

/// A label with its typed run (in characters) washed in accent, or bold with no wash inside the highlighted row.
pub fn washed(
    label: &str,
    run: Option<(usize, usize)>,
    lifted: bool,
    wash: Hsla,
    spacing: f32,
) -> Div {
    let (start, end) = run.map_or((0, 0), |(start, length)| (start, start + length));
    if spacing > 0. && label.chars().all(spaceable) {
        return div().flex().child(Painted(Tracked {
            label: label.to_owned(),
            run: (start, end),
            lifted,
            wash,
            spacing,
            letters: Vec::new(),
        }));
    }
    if run.is_none() {
        return div().child(SharedString::from(label.to_owned()));
    }
    if !lifted
        && label.chars().any(|c| {
            matches!(
                unicode_bidi::bidi_class(c),
                unicode_bidi::BidiClass::R | unicode_bidi::BidiClass::AL
            )
        })
    {
        let (range, _) = highlight(label, start, end, false, wash);
        let label = SharedString::from(label.to_owned());
        return div()
            .relative()
            .whitespace_nowrap()
            .child(bidi_wash(label.clone(), range, wash))
            .child(label);
    }
    // One shaped line, so a mirrored window moves the label whole and never reorders its pieces.
    div().whitespace_nowrap().child(
        StyledText::new(label.to_owned())
            .with_highlights([highlight(label, start, end, lifted, wash)]),
    )
}

/// A label with its fuzzy-matched UTF-8 byte ranges highlighted.
pub(super) fn washed_runs(
    label: &str,
    ranges: impl IntoIterator<Item = Range<usize>>,
    wash: Hsla,
    ink: Hsla,
) -> StyledText {
    let style = HighlightStyle {
        background_color: Some(wash),
        color: Some(ink),
        ..HighlightStyle::default()
    };
    StyledText::new(label.to_owned())
        .with_highlights(ranges.into_iter().map(|range| (range, style)))
}

// Fuzzy runs are sorted and disjoint, so both ends advance through the label.
pub(super) fn match_bytes<'a>(
    text: &'a str,
    runs: &'a [(usize, usize)],
) -> impl Iterator<Item = Range<usize>> + 'a {
    let mut chars = text.char_indices();
    let mut consumed = 0;
    let mut byte_at = move |at| {
        if at > consumed {
            let _ = chars.nth(at - consumed - 1);
            consumed = at;
        }
        chars.offset()
    };
    runs.iter().filter_map(move |&(start, len)| {
        let from = byte_at(start);
        let to = byte_at(start + len);
        (from < to).then_some(from..to)
    })
}

#[cfg(test)]
thread_local! {
    pub(super) static BIDI_EDGE_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Ends a wash at the next unmatched visual edge, regardless of logical text order.
pub(super) fn paint_bidi_wash(
    line: &LineLayout,
    mut bounds: Bounds<Pixels>,
    wash: Hsla,
    matches: impl Fn(usize) -> bool,
    window: &mut Window,
) {
    bounds.size.width = line.width;
    let mut edges: Vec<_> = line
        .runs
        .iter()
        .flat_map(|run| &run.glyphs)
        .map(|glyph| (glyph.position.x, glyph.index))
        .collect();
    edges.sort_unstable_by(|(a, _), (b, _)| f32::from(*a).total_cmp(&f32::from(*b)));
    // Glyphs at the same x share the cell ending at the next distinct edge.
    let visual = edges.chunk_by(|a, b| a.0 == b.0).map(|cell| {
        #[cfg(test)]
        BIDI_EDGE_VISITS.set(BIDI_EDGE_VISITS.get() + cell.len());
        (cell[0].0, cell.iter().any(|&(_, byte)| matches(byte)))
    });
    window.with_unmirrored(bounds, |window| {
        let mut start = None;
        for (x, matched) in visual.chain([(line.width, false)]) {
            if matched {
                start.get_or_insert(x);
            } else if let Some(from) = start.take()
                && from < x
            {
                window.paint_quad(fill(
                    Bounds::new(
                        point(bounds.left() + from, bounds.top()),
                        size(x - from, bounds.size.height),
                    ),
                    wash,
                ));
            }
        }
    });
}

// GPUI's decoration painter can collapse a right-to-left match near the visual end.
fn bidi_wash(label: SharedString, range: Range<usize>, wash: Hsla) -> impl IntoElement {
    canvas(
        move |_, window, _| {
            let style = window.text_style();
            let size = style.font_size.to_pixels(window.rem_size());
            let run = style.to_run(label.len());
            window.text_system().layout_line(&label, size, &[run], None)
        },
        move |bounds, line, window, _| {
            paint_bidi_wash(&line, bounds, wash, |byte| range.contains(&byte), window);
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// A spaced label set as CSS letter-spacing sets it: each letter placed at the advances and gaps before it, where a box per letter rounds every advance and gap to the pixel and tracks the label wider than the boards.
struct Tracked {
    label: String,
    run: (usize, usize),
    lifted: bool,
    wash: Hsla,
    spacing: f32,
    letters: Vec<AnyElement>,
}

impl Leaf for Tracked {
    type Prepaint = ();

    fn layout(&mut self, window: &mut Window, cx: &mut App) -> LayoutId {
        let face = window.text_style();
        let font_size = face.font_size.to_pixels(window.rem_size());
        let mut x = 0.;
        self.letters.clear();
        for (index, letter) in self.label.chars().enumerate() {
            let inside = index >= self.run.0 && index < self.run.1;
            let letter = letter.to_string();
            let mut run = face.to_run(letter.len());
            let piece = div().absolute().top_0().left(px(x));
            let piece = match (inside, self.lifted) {
                (false, _) => piece,
                (true, true) => {
                    run.font.weight = FontWeight::BOLD;
                    piece.font_weight(FontWeight::BOLD)
                }
                (true, false) => piece.bg(self.wash),
            };
            let line = window
                .text_system()
                .layout_line(&letter, font_size, &[run], None);
            x += f32::from(line.width) + self.spacing;
            self.letters
                .push(piece.child(SharedString::from(letter)).into_any_element());
        }
        let letters: Vec<LayoutId> = self
            .letters
            .iter_mut()
            .map(|letter| letter.request_layout(window, cx))
            .collect();
        let style = Style {
            size: size(
                px(x).into(),
                face.line_height_in_pixels(window.rem_size()).into(),
            ),
            flex_shrink: 0.,
            ..Style::default()
        };
        window.request_layout(style, letters, cx)
    }
    fn prepaint(&mut self, _: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        for letter in &mut self.letters {
            letter.prepaint(window, cx);
        }
    }
    fn paint(&mut self, _: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) {
        for letter in &mut self.letters {
            letter.paint(window, cx);
        }
    }
}

/// The typed run's byte range and its style: bold on the highlighted row, else the accent wash.
fn highlight(
    label: &str,
    start: usize,
    end: usize,
    lifted: bool,
    wash: Hsla,
) -> (Range<usize>, HighlightStyle) {
    let at = |chars: usize| {
        label
            .char_indices()
            .nth(chars)
            .map_or(label.len(), |(byte, _)| byte)
    };
    let style = if lifted {
        HighlightStyle {
            font_weight: Some(FontWeight::BOLD),
            ..HighlightStyle::default()
        }
    } else {
        HighlightStyle {
            background_color: Some(wash),
            ..HighlightStyle::default()
        }
    };
    (at(start)..at(end), style)
}

/// An overlay's ground: sinks hover, presses and the wheel, and a left or right pointer click closes; a keyboard click never does.
pub fn ground<E: StatefulInteractiveElement>(
    element: E,
    close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> E {
    let close = Rc::new(close);
    let aux = Rc::clone(&close);
    element
        .occlude()
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .on_click(move |event, window, cx| {
            if !event.is_keyboard() {
                close(event, window, cx);
            }
        })
        .on_aux_click(move |event, window, cx| {
            if event.is_right_click() {
                aux(event, window, cx);
            }
        })
}

/// A card on that ground keeps its own presses and wheel, so only the ground around it closes.
pub fn card<E: InteractiveElement>(element: E) -> E {
    element
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_scroll(|_, _, cx| cx.stop_propagation())
}

/// The checkbox every surface draws: empty against filled, the tick and the mixed bar cut in the surface.
pub fn check(state: Master, ink: &Ink, corner: f32, s: Scale) -> Div {
    check_enabled(state, ink, corner, s, true)
}

pub(super) fn check_enabled(state: Master, ink: &Ink, corner: f32, s: Scale, enabled: bool) -> Div {
    let filled = matches!(state, Master::All | Master::Some);
    let colors = ink.controls;
    let side = s.even(CHECK);
    crate::controls::checkbox_state(colors, corner, px(side), filled, enabled)
        .when(state == Master::All, |box_| {
            let tick = crate::controls::checkbox_tick_size(side);
            box_.child(mark(
                "checkmark-bold",
                tick,
                if enabled {
                    colors.on_accent
                } else {
                    colors.segments.ghost_ink
                },
            ))
        })
        .when(state == Master::Some, |box_| {
            box_.child(div().w(px(s.even(8.))).h(px(2.)).bg(colors.on_accent))
        })
}
