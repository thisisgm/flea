use super::*;

// Sample names: U+26A0 U+FE0F and U+2764 U+FE0F take two cells in tmux, kitty and foot; U+FE0F after a letter takes none.
#[test]
fn an_emoji_variation_selector_widens_its_text_style_base() {
    for name in ["\u{26a0}\u{fe0f}", "\u{2764}\u{fe0f}"] {
        assert_eq!(text_width(name), 2, "{name}");
        assert_eq!(text_width(&fit(&format!("{name}.txt"), 9)), 9);
        assert_eq!(fit(name, 1), &name[..3], "the pair never overruns its field");
        assert_eq!(Wrapped::new(&name.repeat(3), 4).map(text_width).collect::<Vec<_>>(), [4, 2]);
        assert_eq!(visual::caret(name, name.len()), 2);
    }
    assert_eq!(text_width("\u{26a0}"), 1);
    assert_eq!(text_width("a\u{fe0f}"), 1);
    assert_eq!(text_width("\u{1f600}\u{fe0f}"), 2, "an emoji that is already wide stays two cells");
    // An Arabic letter puts the whole text through the visual order; the last letter still reads left to right.
    let mixed = "a\u{627}b\u{26a0}\u{fe0f}c";
    assert_eq!(visual::caret(mixed, mixed.len()), text_width(mixed));
}
