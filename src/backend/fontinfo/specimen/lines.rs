use super::{Colour, Request, Slot, CODE_CELLS, INKS, MAX_PX, ROWS};
use std::borrow::Cow;
use swash::text::{ClusterBreak, Codepoint};

#[path = "code.rs"]
mod code;
use code::MenuLine;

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

    fn code(tokens: MenuLine, px: u16, foreground: Colour, inks: [Colour; INKS]) -> Self {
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
    let foreground = request.foreground;
    let plain = |text, px| Line::plain(text, px, foreground);
    // A display line for comparing contours; the requested sizes are preserved for body text.
    let display = |px: u16| (px * 3).min(MAX_PX);
    match request.slot {
        Slot::Look => [
            plain("Aa Bb", display(large)),
            plain("ABCDEFGHIJKLMNOPQRSTUVWXYZ", (large + medium) / 2),
            plain("abcdefghijklmnopqrstuvwxyz", (large + medium) / 2),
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

pub(super) fn example(
    request: &Request<'_>,
    index: usize,
    inks: [Colour; INKS],
) -> [Line<'static>; CODE_CELLS] {
    let [large, medium, _] = request.sizes;
    let column = matches!(request.slot, Slot::Column);
    let px = if column { medium } else { large };
    code::example(column, index).map(|tokens| Line::code(tokens, px, request.foreground, inks))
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
