use super::*;

// Typical 1x dimensions from the two JetBrains Mono sheets. Exercise placement without
// uploading anything, including when a resize leaves less room than the caption.
const LOOK: [(u32, u32); font::INKED_SHEET_FILES] = [
    (200, 90),
    (283, 27),
    (283, 27),
    (480, 23),
    (570, 32),
    (389, 23),
    (312, 19),
    (192, 54),
];
const COLUMN: [(u32, u32); font::INKED_SHEET_FILES] = [
    (137, 62),
    (190, 19),
    (190, 19),
    (182, 19),
    (137, 23),
    (137, 23),
    (110, 23),
    (168, 48),
];

fn frame(width: f32, height: f32, column: bool) -> Frame {
    Frame {
        width,
        height,
        window_scale: 1.,
        ratio: 1.,
        column,
    }
}

#[test]
fn font_sheet_preserves_character_groups_and_fits_narrow_panes() {
    let wide = frame(1048., 680., false);
    let full = wide.place(LOOK.into_iter(), 14., 1., true);
    assert!(full.lines.iter().all(Option::is_some));
    assert_eq!(full.lines[0].unwrap().size, size(px(200.), px(90.)));
    assert_eq!(full.facts.x, px(40.));
    assert!(full.facts.y + px(14.) < full.lines[0].unwrap().top());
    let narrow = frame(360., 500., false);
    let placed = narrow.place(LOOK.into_iter(), 14., 1., true);
    assert!(placed.lines[4].is_none(), "omit the oversized duplicate");
    assert!(placed.lines[6].is_some());
    assert!(placed.lines[font::SPECIMEN_LINES].is_some());
    let column = frame(190., 510., true);
    let compact = column.place(COLUMN.into_iter(), 14., 1., true);
    assert!(compact.lines.iter().all(Option::is_some));
    assert!(compact.lines[font::SPECIMEN_LINES].is_some());
    let cramped = frame(100., 92., true).place(COLUMN.into_iter(), 14., 1., true);
    assert!(cramped.lines[font::SPECIMEN_LINES].is_none());
    assert!(!cramped.lines[0].unwrap().is_empty());
    assert!(cramped.lines[4..].iter().all(Option::is_none));
}

#[test]
fn font_resize_keeps_samples_and_code_in_order_without_overlapping_facts() {
    for (column, sheet) in [(true, COLUMN), (false, LOOK)] {
        for (scale, ratio) in [(1., 1.), (1.25, 16. / 12.), (2., 1.5)] {
            for width in [92., 180., 256., 420., 1200.] {
                for height in [28., 76., 160., 245., 322., 400., 600., 864.] {
                    let frame = Frame {
                        width,
                        height,
                        ratio,
                        window_scale: scale,
                        column,
                    };
                    let physical = |v| (v as f32 * ratio * scale).round() as u32;
                    let sizes = sheet.into_iter().map(|(w, h)| (physical(w), physical(h)));
                    let caption = 14. * ratio;
                    let placed = frame.place(sizes, caption, scale, true);
                    let mut bottom = placed.facts.y + px(caption);
                    for line in placed.lines.iter().flatten() {
                        assert!(line.top() >= bottom);
                        assert!(line.left() >= px(0.) && line.right() <= px(width));
                        assert!((0. ..=1. / scale + 0.001)
                            .contains(&f32::from(placed.facts.x - line.left())));
                        bottom = line.bottom();
                    }
                    assert!(bottom <= px(height));
                    assert_eq!(placed.lines[1].is_some(), placed.lines[2].is_some());
                    if column {
                        assert!(placed.lines[4..font::SPECIMEN_LINES]
                            .iter()
                            .all(|line| line.is_some() == placed.lines[4].is_some()));
                    }
                }
            }
        }
    }
}

#[test]
fn font_script_fallback_keeps_the_original_quick_look_inset_and_omits_code() {
    let pane = frame(902., 547., false);
    let sizes = [(270, 40), (185, 30), (125, 20)];
    let placed = pane.place(sizes.into_iter(), 16., 1., false);
    let (x, _, y, _) = font::layout((902., 547.), 160., 1.);
    assert_eq!(placed.facts, point(px(x as f32), px(y as f32)));
    assert!(placed
        .lines
        .iter()
        .flatten()
        .all(|line| line.left() == placed.facts.x));
    assert_eq!(placed.lines.len(), 3);
}

#[test]
fn code_is_one_plain_band_after_the_samples() {
    let sheet = frame(360., 510., true).place(COLUMN.into_iter(), 14., 1., true);
    let code = sheet.lines[font::SPECIMEN_LINES].unwrap();
    assert_eq!(code.size, size(px(168.), px(48.)));
    assert_eq!(code.left(), sheet.facts.x - px(1.));
    assert_eq!(code.top() - sheet.lines[6].unwrap().bottom(), px(13.));

    let mut skipped_code = COLUMN;
    skipped_code[font::SPECIMEN_LINES] = (1, 1);
    let skipped = frame(360., 510., true).place(skipped_code.into_iter(), 14., 1., true);
    assert!(skipped.lines[..font::SPECIMEN_LINES]
        .iter()
        .all(Option::is_some));
    assert!(skipped.lines[font::SPECIMEN_LINES].is_none());
}

#[test]
fn font_r2_surviving_sentence_starts_a_new_group() {
    let pane = frame(360., 500., false);
    let placed = pane.place(LOOK.into_iter(), 14., 1., true);
    assert!(placed.lines[4].is_none());
    let digits = placed.lines[3].unwrap();
    let sentence = placed.lines[5].unwrap();
    let padding = digits.size.width / LOOK[3].0 as f32 + sentence.size.width / LOOK[5].0 as f32;
    let gap = sentence.top() - digits.bottom() + padding;
    assert!(
        (f32::from(gap) - font::SPACING as f32).abs() <= 1.,
        "{gap:?}"
    );
}

#[test]
fn font_r3_character_rows_share_the_narrowest_fit() {
    let placed = frame(420., 624., false).place(LOOK.into_iter(), 14., 1., true);
    let limiting = f32::from(placed.lines[3].unwrap().size.width) / LOOK[3].0 as f32;
    assert!(limiting < 1.);
    for (index, (_, height)) in LOOK.into_iter().enumerate().take(4).skip(1) {
        let row = placed.lines[index].unwrap();
        assert!((f32::from(row.size.height) - limiting * height as f32).abs() < 0.001);
    }
}
