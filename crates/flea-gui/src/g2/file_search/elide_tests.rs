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

thread_local! {
    static STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// One glyph or character looked at by a cut.
pub(super) fn count_step() {
    STEPS.with(|steps| steps.set(steps.get() + 1));
}

fn steps<R>(cut: impl FnOnce() -> R) -> (usize, R) {
    STEPS.with(|steps| steps.set(0));
    let cut = cut();
    (STEPS.with(std::cell::Cell::get), cut)
}

/// The plain rule both cuts follow: sum the glyphs of every candidate anew and keep the longest that fits.
fn by_hand(full: &GlyphRun, text: &str, room: f32, ellipsis: f32, tail: bool) -> String {
    let line = full.line();
    let glyphs = line.runs.iter().flat_map(|run| &run.glyphs);
    let mut edges: Vec<(f32, usize)> = glyphs
        .map(|glyph| (glyph.position.x.into(), glyph.index))
        .collect();
    edges.sort_unstable_by(|left, right| left.0.total_cmp(&right.0));
    let ends = edges.iter().skip(1).map(|edge| edge.0);
    let ends: Vec<f32> = ends.chain([f32::from(line.width)]).collect();
    let extent = |kept: &dyn Fn(usize) -> bool| -> f32 {
        let glyphs = edges.iter().zip(&ends);
        let kept = glyphs.filter(|((_, index), _)| kept(*index));
        kept.map(|((start, _), end)| end - start).sum()
    };
    let cuts = text.char_indices().map(|(at, _)| at).chain([text.len()]);
    if tail {
        let cut = cuts
            .into_iter()
            .find(|cut| extent(&|index| index >= *cut) + ellipsis <= room)
            .unwrap_or(text.len());
        return format!("{ELLIPSIS}{}", &text[cut..]);
    }
    let keep = cuts
        .take_while(|cut| extent(&|index| index < *cut) + ellipsis <= room)
        .last();
    format!("{}{ELLIPSIS}", text[..keep.unwrap_or(0)].trim_end())
}

#[test]
fn both_cuts_match_the_plain_rule_in_every_script() {
    let hebrew = "\u{5d0}\u{5d1}\u{5d2}\u{5d3} \u{5d4}\u{5d5}\u{5d6}\u{5d7}\u{5d8}\u{5d9}";
    let arabic =
        "\u{645}\u{62c}\u{644}\u{62f} \u{627}\u{644}\u{62a}\u{642}\u{627}\u{631}\u{64a}\u{631}";
    let marks = "re\u{301}sume\u{301}/\u{65e5}\u{672c}\u{8a9e}/office fi ffl";
    let mixed = format!("in ~/{hebrew}/reports/{arabic}/2024");
    let mut cx = real_cx();
    let window = cx.add_window(|_, _| Empty);
    let typeface = bench_typeface();
    window
        .update(&mut cx, |_, window, _| {
            let size = typeface.caption;
            let ellipsis = f32::from(shape(ELLIPSIS, size, &typeface, window).line().width);
            for text in ["in ~/Work/clients/northwind", hebrew, arabic, marks, &mixed] {
                let full = shape(text, size, &typeface, window);
                let width = f32::from(full.line().width);
                for share in 0..40 {
                    let room = width * share as f32 / 40. + 0.013;
                    let head = right_elide(&full, text, room, ellipsis);
                    let tail = left_elide(&full, text, room, ellipsis);
                    let hand = |tail| by_hand(&full, text, room, ellipsis, tail);
                    assert_eq!(head, hand(false), "{text:?} in {room}");
                    assert_eq!(tail, hand(true), "{text:?} in {room}");
                }
            }
        })
        .unwrap();
}

#[test]
fn a_cut_looks_at_each_letter_of_a_deep_path_once() {
    let left_to_right = format!("in /{}", "deep/".repeat(410));
    let right_to_left = "\u{5d0}\u{5d1}\u{5d2}\u{5d3}/".repeat(410);
    let mut cx = real_cx();
    let window = cx.add_window(|_, _| Empty);
    let typeface = bench_typeface();
    window
        .update(&mut cx, |_, window, _| {
            let size = typeface.caption;
            let ellipsis = f32::from(shape(ELLIPSIS, size, &typeface, window).line().width);
            for text in [&left_to_right, &right_to_left] {
                let letters = text.chars().count();
                assert!(letters >= 2048);
                let full = shape(text, size, &typeface, window);
                let width = f32::from(full.line().width);
                for room in [0., ellipsis, 200., width / 2., width - 1.] {
                    for tail in [false, true] {
                        let (looked, _) = steps(|| match tail {
                            true => left_elide(&full, text, room, ellipsis),
                            false => right_elide(&full, text, room, ellipsis),
                        });
                        assert!(
                            looked <= 2 * letters + 2,
                            "{looked} steps for {letters} letters in {room} px, tail {tail}"
                        );
                    }
                }
            }
        })
        .unwrap();
}

/// The narrow strip at large text has no room for the folder, so typing in it never measures one.
#[test]
fn a_strip_without_room_for_the_folder_never_cuts_it() {
    let mut cx = real_cx();
    let window = cx.add_window(|_, _| Empty);
    let mut typeface = bench_typeface();
    typeface.body = px(20.);
    typeface.caption = px(18.);
    let words = super::super::Words {
        query: "report-1".into(),
        scope: format!("in /{}", "deep/".repeat(410)),
        note: "12 found".into(),
        count: "12".into(),
        way_out: "esc returns".into(),
        typing: true,
        ..Default::default()
    };
    window
        .update(&mut cx, |_, window, _| {
            let strip = || super::super::prepare(&words, 380., &typeface, window);
            let (looked, prepared) = steps(strip);
            assert_eq!(prepared.boxes.scope_w, 0.);
            assert!(looked <= 64, "{looked} steps for a folder nobody sees");
        })
        .unwrap();
}
