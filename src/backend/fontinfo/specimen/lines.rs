use super::{Colour, Request, Slot, INKS, MAX_PX, ROWS};
use std::borrow::Cow;
use swash::text::{ClusterBreak, Codepoint};

#[path = "code.rs"]
mod code;
use code::Tokens;
use flea::ui_logic_doc_preview::font::CODE_LINES;

pub(super) struct Line<'a> {
    pub text: Cow<'a, str>,
    pub px: u16,
    foreground: Colour,
    byte_inks: Vec<Colour>,
}

impl<'a> Line<'a> {
    pub(super) fn plain(text: &'a str, px: u16, foreground: Colour) -> Self {
        Self {
            text: Cow::Borrowed(text),
            px,
            foreground,
            byte_inks: Vec::new(),
        }
    }

    pub(super) fn ink(&self, cluster: u32) -> Colour {
        self.byte_inks
            .get(cluster as usize)
            .copied()
            .unwrap_or(self.foreground)
    }

    fn code(tokens: Tokens, px: u16, foreground: Colour, inks: [Colour; INKS]) -> Self {
        let mut text = String::new();
        let mut byte_inks = Vec::new();
        for &(token, role) in tokens {
            text.push_str(token);
            byte_inks.extend(std::iter::repeat_n(
                inks.get(role as usize).copied().unwrap_or(foreground),
                token.len(),
            ));
        }
        Self {
            text: Cow::Owned(text),
            px,
            foreground,
            byte_inks,
        }
    }
}

pub(super) fn specimens<'a>(request: &Request<'a>) -> [Line<'a>; ROWS] {
    let [large, medium, small] = request.sizes;
    // These sizes are already logical, so the alphabet keeps the same integer size at every density.
    let alphabet = (large + medium) / 2;
    let foreground = request.foreground;
    let plain = |text, px| Line::plain(text, px, foreground);
    // A display line for comparing contours; the requested sizes are preserved for body text.
    let max_display = (f32::from(MAX_PX) / request.scale) as u16;
    let display = |px: u16| (px * 3).min(max_display);
    match request.slot {
        Slot::Look => [
            plain("Aa Bb", display(large)),
            plain("ABCDEFGHIJKLMNOPQRSTUVWXYZ", alphabet),
            plain("abcdefghijklmnopqrstuvwxyz", alphabet),
            plain(
                "0123456789 {} [] () <> -> => != :: += / * & | # $ % @",
                medium,
            ),
            plain(request.text, large),
            plain(request.text, medium),
            plain(request.text, small),
        ],
        Slot::Column => {
            let [first, second, third] = split_sentence(request.text);
            [
                plain("Aa Bb", display(medium)),
                plain("ABCDEFGHIJKLMNOPQRSTUVWXYZ", small),
                plain("abcdefghijklmnopqrstuvwxyz", small),
                plain("0123456789 {} [] -> => !=", small),
                plain(first, medium),
                plain(second, medium),
                plain(third, medium),
            ]
        }
    }
}

pub(super) fn example(request: &Request<'_>, inks: [Colour; INKS]) -> [Line<'static>; CODE_LINES] {
    let [_, medium, _] = request.sizes;
    code::SAMPLE.map(|tokens| Line::code(tokens, medium, request.foreground, inks))
}

fn split_sentence(text: &str) -> [&str; 3] {
    let mut balanced = [text; 3];
    let text = text.trim();
    let cuts: Vec<_> = text
        .match_indices(char::is_whitespace)
        .map(|(index, _)| index)
        .collect();
    let mut best = usize::MAX;
    for (index, &first) in cuts.iter().enumerate() {
        for &second in &cuts[index + 1..] {
            let parts = [
                text[..first].trim_end(),
                text[first..second].trim(),
                text[second..].trim_start(),
            ];
            if !parts.iter().all(|part| has_word(part)) {
                continue;
            }
            let cost = parts.iter().map(|part| part.chars().count().pow(2)).sum();
            if cost < best {
                best = cost;
                balanced = parts;
            }
        }
    }
    balanced
}

fn has_word(text: &str) -> bool {
    let continuation = |ch: char| {
        matches!(
            ch.cluster_break(),
            ClusterBreak::EX | ClusterBreak::SM | ClusterBreak::ZWJ
        )
    };
    // Trimming the separating space must not strand any marks attached to it.
    !text.starts_with(continuation)
        && text
            .chars()
            .any(|ch| ch.is_alphanumeric() && !continuation(ch))
}

#[cfg(test)]
#[test]
fn sentence_splits_at_spaces_only_when_each_line_has_a_word() {
    let short = " Cafe\u{301} \u{200d} \u{200b} ";
    assert_eq!(split_sentence(short), [short; 3]);
    let words = "Cafe\u{301} \u{200d} near home";
    let parts = split_sentence(words);
    assert_eq!(parts.join(" "), words);
    assert!(parts.iter().all(|part| has_word(part)));
    let stray_mark = "one \u{301}two three";
    assert_eq!(split_sentence(stray_mark), [stray_mark; 3]);
}

#[cfg(test)]
#[test]
fn font_r2_default_code_size_matches_the_medium_sentence_in_both_slots() {
    for body in [12., 14., 20.] {
        for scale in [1., 2.] {
            let sizes = flea::ui_logic_doc_preview::font::physical(body / 12., 1.);
            for slot in [Slot::Look, Slot::Column] {
                let request = Request {
                    input: Default::default(),
                    output: Default::default(),
                    kind: super::Kind::Sheet(None),
                    slot,
                    foreground: [0; 3],
                    sizes: sizes.map(|px| px as u16),
                    code_size: None,
                    scale,
                    text: "The quick brown fox",
                };
                assert!(example(&request, [[0; 3]; INKS])
                    .iter()
                    .all(|line| line.px == request.sizes[1]));
            }
        }
    }
}
