#[path = "snippets.rs"]
mod snippets;
use flea::ui_logic_doc_preview::font::{CODE_CELLS, EXAMPLES};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Role {
    Red,
    Green,
    Yellow,
    Blue,
    Magenta,
    Cyan,
    Text,
}

use Role::{Blue, Cyan, Green, Magenta, Red, Text, Yellow};
pub(super) type MenuLine = &'static [(&'static str, Role)];

const LANGUAGES: usize = EXAMPLES.len();

pub(super) fn example(column: bool, index: usize) -> [MenuLine; CODE_CELLS] {
    let first = if column { COLUMN[index] } else { LOOK[index] };
    let (short, long) = snippets::MULTILINE[index];
    // Leave unused rows transparent below shorter examples.
    let mut lines: [MenuLine; CODE_CELLS] = [&[]; CODE_CELLS];
    lines[0] = first;
    let (middle, last) = lines[1..].split_at_mut(short.len());
    middle.copy_from_slice(&short);
    last[..long.len()].copy_from_slice(long);
    lines
}

// Markdown opens the sheet; the Omarchy menu samples follow.
pub(super) const LOOK: [MenuLine; LANGUAGES] = [
    &[
        ("# ", Magenta),
        ("Field notes", Blue),
        (" for ", Text),
        ("`day-01`", Green),
    ],
    &[
        ("puts", Blue),
        (" [", Text),
        ("1", Yellow),
        (", ", Text),
        ("2", Yellow),
        (", ", Text),
        ("3", Yellow),
        ("].", Text),
        ("map", Blue),
        (" { ", Text),
        ("|", Cyan),
        ("n", Text),
        ("|", Cyan),
        (" n ", Text),
        ("*", Cyan),
        (" ", Text),
        ("2", Yellow),
        (" }", Text),
    ],
    &[
        ("let", Magenta),
        (" nums: ", Text),
        ("Vec", Yellow),
        ("<_> ", Text),
        ("=", Cyan),
        (" (", Text),
        ("1", Yellow),
        ("..=", Cyan),
        ("3", Yellow),
        (").", Text),
        ("collect", Blue),
        ("();", Text),
    ],
    &[
        ("const", Magenta),
        (" greet ", Text),
        ("=", Cyan),
        (" (name: ", Text),
        ("string", Yellow),
        (") ", Text),
        ("=>", Cyan),
        (" ", Text),
        ("`Hi ${name}`", Green),
        (";", Text),
    ],
    &[
        ("fmt.", Text),
        ("Println", Blue),
        ("(", Text),
        ("\"Hello, world!\"", Green),
        (")", Text),
    ],
    &[
        ("$name", Red),
        (" ", Text),
        ("=", Cyan),
        (" ", Text),
        ("\"world\"", Green),
        ("; ", Text),
        ("echo", Magenta),
        (" ", Text),
        ("\"Hello, $name!\"", Green),
        (";", Text),
    ],
    &[
        ("std", Text),
        ("::", Cyan),
        ("cout", Blue),
        (" ", Text),
        ("<<", Cyan),
        (" ", Text),
        ("\"Hello, world!\"", Green),
        (" ", Text),
        ("<<", Cyan),
        (" std", Text),
        ("::", Cyan),
        ("endl", Blue),
        (";", Text),
    ],
    &[
        ("System", Yellow),
        (".out.", Text),
        ("println", Blue),
        ("(", Text),
        ("\"Hello, world!\"", Green),
        (");", Text),
    ],
];

pub(super) const COLUMN: [MenuLine; LANGUAGES] = [
    &[("# ", Magenta), ("Field notes", Blue)],
    &[
        ("puts", Blue),
        (" [", Text),
        ("1", Yellow),
        ("].", Text),
        ("map", Blue),
        (" { ", Text),
        ("|", Cyan),
        ("n", Text),
        ("|", Cyan),
        (" n }", Text),
    ],
    &[
        ("let", Magenta),
        (" v: ", Text),
        ("Vec", Yellow),
        ("<_> ", Text),
        ("=", Cyan),
        (" ", Text),
        ("f", Blue),
        ("();", Text),
    ],
    &[
        ("const", Magenta),
        (" f ", Text),
        ("=", Cyan),
        (" x ", Text),
        ("=>", Cyan),
        (" x ", Text),
        ("+", Cyan),
        (" ", Text),
        ("1", Yellow),
        (";", Text),
    ],
    &[
        ("fmt.", Text),
        ("Println", Blue),
        ("(", Text),
        ("\"Hi\"", Green),
        (")", Text),
    ],
    &[
        ("$x", Red),
        (" ", Text),
        ("=", Cyan),
        (" ", Text),
        ("\"Hi\"", Green),
        ("; ", Text),
        ("echo", Magenta),
        (" ", Text),
        ("$x", Red),
        (";", Text),
    ],
    &[
        ("std", Text),
        ("::", Cyan),
        ("cout", Blue),
        (" ", Text),
        ("<<", Cyan),
        (" ", Text),
        ("\"Hi\"", Green),
        (";", Text),
    ],
    &[
        ("System", Yellow),
        (".out.", Text),
        ("println", Blue),
        ("(", Text),
        ("1", Yellow),
        (");", Text),
    ],
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn examples_keep_the_original_line_and_fit_the_column() {
        for (column, originals) in [(true, COLUMN), (false, LOOK)] {
            for (index, original) in originals.into_iter().enumerate() {
                let lines = example(column, index);
                assert_eq!(lines[0], original);
                for (row, line) in lines.into_iter().enumerate() {
                    let text: String = line.iter().map(|(token, _)| *token).collect();
                    let blank = if index == 0 {
                        matches!(row, 5 | 10)
                    } else {
                        row >= 11
                    };
                    assert_eq!(text.is_empty(), blank, "language {index}, row {row}");
                    assert!(text.bytes().all(|byte| (b' '..=b'~').contains(&byte)));
                    assert!(!text.ends_with(' '), "{text:?}");
                    if column || row > 0 {
                        assert!(text.len() <= 30, "{text:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn both_multiline_samples_use_distinct_syntax_inks() {
        for index in 0..LANGUAGES {
            let lines = example(true, index);
            for snippet in [&lines[1..4], &lines[4..]] {
                let mut inks = [false; Text as usize];
                for &(token, role) in snippet.iter().flat_map(|line| line.iter()) {
                    if let Some(ink) = inks.get_mut(role as usize) {
                        assert!(!token.trim().is_empty());
                        *ink = true;
                    }
                }
                assert!(inks.into_iter().filter(|used| *used).count() >= 3);
            }
        }
    }
}
