use flea::ui_logic_doc_preview::font::CODE_LINES;

#[derive(Clone, Copy)]
pub(super) enum Role {
    Green = 1,
    Blue = 3,
    Magenta = 4,
    Text = 6,
}

use Role::{Blue, Green, Magenta, Text};
pub(super) type Tokens = &'static [(&'static str, Role)];

pub(super) const SAMPLE: [Tokens; CODE_LINES] = [
    &[
        ("fn", Magenta),
        (" ", Text),
        ("greet", Blue),
        ("() {", Text),
    ],
    &[
        ("    ", Text),
        ("println!", Blue),
        ("(", Text),
        (r#""Hello!""#, Green),
        (");", Text),
    ],
    &[("}", Text)],
];
