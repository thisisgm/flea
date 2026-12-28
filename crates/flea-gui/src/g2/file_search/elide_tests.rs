//! A caption cut to its room keeps its first letters whichever way it reads.
use super::*;
use crate::list::bench::{bench_typeface, real_cx};
use gpui::Empty;

/// How many letters a cut keeps of `text` when `share` of its width is free.
fn kept(text: &str, share: f32) -> usize {
    let mut cx = real_cx();
    let window = cx.add_window(|_, _| Empty);
    let typeface = bench_typeface();
    window
        .update(&mut cx, |_, window, _| {
            let size = typeface.caption;
            let full = shape(text, size, &typeface, window);
            let width = f32::from(full.line().width);
            let ellipsis = f32::from(shape(ELLIPSIS, size, &typeface, window).line().width);
            let cut = right_elide(&full, text, width * share, ellipsis);
            let drawn = f32::from(shape(&cut, size, &typeface, window).line().width);
            assert!(drawn <= width * share + 0.5, "{cut:?} is {drawn} px wide");
            let head = cut.strip_suffix(ELLIPSIS).expect("a cut caption says so");
            assert!(
                text.starts_with(head),
                "{cut:?} keeps the start of {text:?}"
            );
            head.chars().count()
        })
        .unwrap()
}

#[test]
fn a_cut_caption_keeps_its_start_in_both_directions() {
    let left_to_right = "twenty letters long.";
    let right_to_left =
        "\u{5d0}\u{5d1}\u{5d2}\u{5d3}\u{5d4}\u{5d5}\u{5d6}\u{5d7}\u{5d8}\u{5d9}".repeat(2);
    for text in [left_to_right, right_to_left.as_str()] {
        let half = kept(text, 0.5);
        assert!((6..=10).contains(&half), "{half} letters of {text:?}");
    }
}
