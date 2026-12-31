//! Tracked (letter-spaced) heading layout with optional word-boundary wrapping for narrow panes.
use crate::leaf::Leaf;
use gpui::{
    div, prelude::*, px, size, AnyElement, App, Bounds, Font, FontWeight, Hsla, LayoutId, Pixels,
    SharedString, Style, TextRun, Window,
};

/// A spaced label set as CSS letter-spacing sets it: each letter placed at the advances and gaps before it, where a box per letter rounds every advance and gap to the pixel and tracks the label wider than the boards.
pub(super) struct Tracked {
    pub(super) label: String,
    pub(super) run: (usize, usize),
    pub(super) lifted: bool,
    pub(super) wash: Hsla,
    pub(super) spacing: f32,
    pub(super) max_width: Option<f32>,
    pub(super) letters: Vec<AnyElement>,
}

struct Placed {
    index: usize,
    ch: char,
    x: f32,
    line: usize,
}

fn char_advance(ch: char, font: &Font, font_size: Pixels, window: &Window) -> f32 {
    let mut buf = [0u8; 4];
    let s = ch.encode_utf8(&mut buf);
    let run = TextRun {
        len: s.len(),
        font: font.clone(),
        color: Default::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    f32::from(
        window
            .text_system()
            .layout_line(s, font_size, &[run], None)
            .width,
    )
}

fn pack_tracked(
    advances: &[(usize, char, f32)],
    spacing: f32,
    max_w: f32,
) -> (Vec<Placed>, f32, usize) {
    let mut placed = Vec::with_capacity(advances.len());
    let mut x = 0.0_f32;
    let mut max_x = 0.0_f32;
    let mut line = 0usize;
    let mut i = 0usize;
    while i < advances.len() {
        if advances[i].1 == ' ' {
            let (index, ch, adv) = advances[i];
            i += 1;
            let step = adv + spacing;
            let mut w_end = i;
            let mut word_w = 0.0_f32;
            while w_end < advances.len() && advances[w_end].1 != ' ' {
                word_w += advances[w_end].2 + spacing;
                w_end += 1;
            }
            if x > 0. && x + step + word_w > max_w {
                line += 1;
                x = 0.;
            } else if x > 0. {
                placed.push(Placed { index, ch, x, line });
                x += step;
                max_x = max_x.max(x);
            }
            continue;
        }
        let mut w_end = i;
        while w_end < advances.len() && advances[w_end].1 != ' ' {
            w_end += 1;
        }
        for &(index, ch, adv) in &advances[i..w_end] {
            let step = adv + spacing;
            if x > 0. && x + step > max_w {
                line += 1;
                x = 0.;
            }
            placed.push(Placed { index, ch, x, line });
            x += step;
            max_x = max_x.max(x);
        }
        i = w_end;
    }
    (placed, max_x, line + 1)
}

/// Counts wrapped lines for a tracked heading using the exact packing geometry `Tracked` paints.
pub(in crate::g2::settings_pages) fn tracked_line_count(
    label: &str,
    font: &Font,
    font_size: Pixels,
    spacing: f32,
    max_w: f32,
    window: &Window,
) -> usize {
    if label.is_empty() || max_w <= 0. {
        return 1;
    }
    let advances: Vec<(usize, char, f32)> = label
        .chars()
        .enumerate()
        .map(|(index, ch)| (index, ch, char_advance(ch, font, font_size, window)))
        .collect();
    pack_tracked(&advances, spacing, max_w).2
}

impl Leaf for Tracked {
    type Prepaint = ();

    fn layout(&mut self, window: &mut Window, cx: &mut App) -> LayoutId {
        let face = window.text_style();
        let font_size = face.font_size.to_pixels(window.rem_size());
        let line_h = f32::from(face.line_height_in_pixels(window.rem_size()));
        let base_font = face.font();
        let mut bold_font = base_font.clone();
        bold_font.weight = FontWeight::BOLD;
        self.letters.clear();
        let advances: Vec<(usize, char, f32)> = self
            .label
            .chars()
            .enumerate()
            .map(|(index, ch)| {
                let inside = index >= self.run.0 && index < self.run.1;
                let font = if inside && self.lifted {
                    &bold_font
                } else {
                    &base_font
                };
                (index, ch, char_advance(ch, font, font_size, window))
            })
            .collect();
        let (placed, width, lines) = if let Some(max_w) = self.max_width {
            let (placed, max_x, lines) = pack_tracked(&advances, self.spacing, max_w);
            (placed, max_x.min(max_w), lines)
        } else {
            let mut x = 0.0_f32;
            let placed = advances
                .iter()
                .map(|&(index, ch, adv)| {
                    let item = Placed {
                        index,
                        ch,
                        x,
                        line: 0,
                    };
                    x += adv + self.spacing;
                    item
                })
                .collect();
            (placed, x, 1)
        };
        for item in placed {
            let inside = item.index >= self.run.0 && item.index < self.run.1;
            let piece = div()
                .absolute()
                .top(px(item.line as f32 * line_h))
                .left(px(item.x));
            let piece = match (inside, self.lifted) {
                (false, _) => piece,
                (true, true) => piece.font_weight(FontWeight::BOLD),
                (true, false) => piece.bg(self.wash),
            };
            self.letters.push(
                piece
                    .child(SharedString::from(item.ch.to_string()))
                    .into_any_element(),
            );
        }
        let letters: Vec<LayoutId> = self
            .letters
            .iter_mut()
            .map(|letter| letter.request_layout(window, cx))
            .collect();
        let style = Style {
            size: size(px(width).into(), px(lines as f32 * line_h).into()),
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
