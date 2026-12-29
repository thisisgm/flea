use super::*;

// Typical 1× dimensions from the two JetBrains Mono sheets. Exercise placement without
// uploading anything, including when a resize leaves less room than the caption.
const LOOK: [(u32, u32); 7] = [
    (200, 90),
    (283, 27),
    (283, 27),
    (480, 23),
    (570, 32),
    (389, 23),
    (312, 19),
];
const COLUMN: [(u32, u32); 7] = [
    (137, 62),
    (190, 19),
    (190, 19),
    (182, 19),
    (137, 23),
    (137, 23),
    (110, 23),
];

fn frame(width: f32, height: f32, column: bool) -> Frame {
    Frame {
        width,
        height,
        scale: 1.,
        ratio: 1.,
        column,
        terminal: None,
    }
}

#[test]
fn wide_editor_stops_halfway_between_its_minimum_and_the_largest_sentence() {
    let mut pane = frame(1362., 1080., false);
    pane.terminal = Some((12., 17.));
    let place =
        |pane: Frame, sizes: [(u32, u32); 7]| pane.place(sizes.into_iter(), (200., 14.), true);
    let wide = place(pane, LOOK);
    let editor = wide.code.unwrap();
    let sentence = wide.lines[4].unwrap();
    assert_eq!(editor.center().x, sentence.center().x);

    let mut short = LOOK;
    short[4..].fill((150, 23));
    let minimum = place(pane, short).code.unwrap();
    assert_eq!(minimum.size.width, px(264.));
    let midpoint = (minimum.size.width + sentence.size.width) / 2.;
    assert!((editor.size.width - midpoint).abs() <= px(1.));
    assert_eq!(minimum.size.height, editor.size.height);

    pane.width = 400.;
    let narrow = place(pane, LOOK);
    assert!(narrow.lines[4].is_none());
    assert_eq!(narrow.code.unwrap().left(), narrow.lines[5].unwrap().left());

    pane.column = true;
    let column = place(pane, COLUMN);
    assert_eq!(column.code.unwrap().size.width, minimum.size.width);
}

#[test]
fn font_sheet_preserves_character_groups_and_fits_narrow_panes() {
    let wide = frame(1048., 680., false);
    let full = wide.place(LOOK.into_iter(), (350., 14.), true);
    assert!(full.lines.iter().all(Option::is_some));
    assert_eq!(full.lines[0].unwrap().size, size(px(200.), px(90.)));
    assert_eq!(full.facts.x, px(349.));
    assert!(full.facts.y + px(14.) < full.lines[0].unwrap().top());
    assert_eq!(font::CODE_ROWS[full.variant], 9);
    let narrow = frame(360., 500., false);
    let placed = narrow.place(LOOK.into_iter(), (280., 14.), true);
    assert!(placed.lines[4].is_none(), "omit the oversized duplicate");
    assert!(placed.lines[6].is_some());
    assert!(placed.code.is_some());
    let column = frame(190., 510., true);
    let compact = column.place(COLUMN.into_iter(), (155., 14.), true);
    assert!(compact.lines.iter().all(Option::is_some));
    assert!(compact.code.is_some());
    let cramped = frame(100., 92., true).place(COLUMN.into_iter(), (70., 14.), true);
    assert!(cramped.code.is_none());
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
                        scale,
                        column,
                        terminal: None,
                    };
                    let physical = |v| (v as f32 * ratio * scale).round() as u32;
                    let sizes = sheet.into_iter().map(|(w, h)| (physical(w), physical(h)));
                    let caption = (frame.room().min(200.), 14. * ratio);
                    let placed = frame.place(sizes, caption, true);
                    let mut bottom = placed.facts.y + px(caption.1);
                    for line in placed.lines.iter().flatten().chain(&placed.code) {
                        assert!(line.top() >= bottom);
                        assert!(line.left() >= px(0.) && line.right() <= px(width));
                        assert!((line.center().x - px(width * 0.5)).abs() <= px(0.51 / scale));
                        bottom = line.bottom();
                    }
                    assert!(bottom <= px(height));
                    assert_eq!(placed.lines[1].is_some(), placed.lines[2].is_some());
                    if column {
                        assert!(placed.lines[4..]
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
    let placed = pane.place(sizes.into_iter(), (240., 16.), true);
    let (x, _, y, _) = font::layout((902., 547.), 160., 1.);
    assert_eq!(placed.facts, point(px(x as f32), px(y as f32)));
    assert!(placed
        .lines
        .iter()
        .flatten()
        .all(|line| line.left() == placed.facts.x));
    assert!(placed.code.is_none());
}

#[test]
fn terminal_code_uses_the_same_row_height_on_both_surfaces() {
    for (column, sizes) in [(true, COLUMN), (false, LOOK)] {
        for cell in [17., 21., 22.] {
            let mut pane = frame(900., 720., column);
            pane.terminal = Some((12., cell));
            let placed = pane.place(sizes.into_iter(), (200., 14.), true);
            let editor = placed.code.unwrap();
            assert_eq!(placed.title_height, px(editor::title_height(pane.ratio)));
            assert_eq!(font::CODE_ROWS[placed.variant], 9);
            assert_eq!(
                editor.size.height - placed.title_height,
                px(9. * cell + 2. * editor::padding(1.))
            );
        }
    }
}

#[test]
fn font_code_grows_with_the_pane_without_displacing_the_specimen() {
    for (column, sheet, heights) in [
        (true, COLUMN, [336., 382., 540.]),
        (false, LOOK, [442., 502., 694.]),
    ] {
        for (expected, height) in heights.into_iter().enumerate() {
            let placed = frame(if column { 260. } else { 900. }, height, column).place(
                sheet.into_iter(),
                (180., 14.),
                true,
            );
            assert!(placed.code.is_some());
            let editor = placed.code.unwrap();
            assert_eq!(editor.center().x, px(if column { 130. } else { 450. }));
            assert!(editor.top() > placed.lines.iter().flatten().next_back().unwrap().bottom());
            assert!(editor.size.height - placed.title_height > px(2. * editor::padding(1.)));
            assert_eq!(placed.variant, expected, "column={column}, height={height}");
        }
    }
}
