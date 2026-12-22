use super::*;

#[test]
fn issue_719_grid_caption_falls_back_to_the_bare_extension() {
    for (name, per, lines, expected, isolated) in [
        ("\u{5d0}2026.mkv", 8., 1., "\u{5d0}20\u{2026}.mkv", ".mkv"),
        (
            "\u{5d0} IMG20260101123456.jpeg",
            8.,
            2.,
            "\u{5d0} IMG202\n\u{2026}56.jpeg",
            "56.jpeg",
        ),
    ] {
        let (shown, suffix_at) = caption(name, per, lines, true, &CELLS);
        assert_eq!(shown, expected);
        assert_eq!(&shown[suffix_at.unwrap()..], isolated);
    }
}

#[test]
fn issue_719_grid_keeps_the_final_suffix_after_dotted_rtl_stems() {
    let arabic = "\u{627}\u{628}\u{62c}\u{62f}\u{647}";
    for (tail, cells, suffix) in [(" 1.2.pdf", 4., ".pdf"), (".a.webm", 5., ".webm")] {
        let name = format!("{arabic}{tail}");
        let caption = grid_caption(&name, cells, 2.);
        assert_eq!(caption.lines().last(), Some(suffix), "{caption:?}");
        assert!(caption.contains('\u{2026}'));
    }
}

#[test]
fn the_board_sample_and_the_samples_beside_it_break_as_gridnames_does() {
    let full = "screenshot-2026-08-30-final-review-for-gm-after-the-bench-v3.png";
    assert_eq!(
        grid_caption(full, 16., 2.),
        "screenshot-2026-\n\u{2026}he-bench-v3.png"
    );
    assert_eq!(
        grid_caption("my-vacation-1.jpeg", 16., 2.),
        "my-vacation-\n1.jpeg"
    );
    assert_eq!(
        grid_caption("a verylongnamewithoutanyspacesatall.png", 16., 2.),
        "a verylongnamewi\n\u{2026}spacesatall.png"
    );
    assert_eq!(grid_caption("IMG_4121.jpg", 16., 2.), "IMG_4121.jpg");
    assert_eq!(grid_caption("abcdef", f64::NAN, 2.), "abcdef");
    assert_eq!(last_line_cells("ab\nc\u{1f389}"), 3);
}

/// The six names issue 805 reports, U+200B standing between the words of the first three.
pub(in crate::grid) const KHMER: [&str; 6] = [
    "\u{1795}\u{17c2}\u{1793}\u{178a}\u{17b8} \u{1793}\u{17b7}\u{1784}\u{200b}\u{1794}\u{179a}\u{17b7}\u{179f}\u{17d2}\u{1790}\u{17b6}\u{1793}\u{200b}\u{179c}\u{17b7}\u{1791}\u{17d2}\u{1799}\u{17b6}\u{200b}\u{1790}\u{17d2}\u{1793}\u{17b6}\u{1780}\u{17cb}\u{1791}\u{17b8}\u{17e1}\u{17e2}.pdf",
    "\u{1782}\u{178e}\u{17b7}\u{178f}\u{179c}\u{17b7}\u{1791}\u{17d2}\u{1799}\u{17b6}\u{200b}\u{1780}\u{17c6}\u{179a}\u{17b7}\u{178f}\u{1781}\u{17d2}\u{1796}\u{179f}\u{17cb}\u{200b}\u{1790}\u{17d2}\u{1793}\u{17b6}\u{1780}\u{17cb}\u{1791}\u{17b8}\u{17e1}\u{17e2}.pdf",
    "\u{1782}\u{178e}\u{17b7}\u{178f}\u{179c}\u{17b7}\u{1791}\u{17d2}\u{1799}\u{17b6}\u{200b}\u{1780}\u{17c6}\u{179a}\u{17b7}\u{178f}\u{200b}\u{1798}\u{17bc}\u{179b}\u{178a}\u{17d2}\u{178b}\u{17b6}\u{1793}\u{200b}\u{1790}\u{17d2}\u{1793}\u{17b6}\u{1780}\u{17cb}\u{1791}\u{17b8}\u{17e1}\u{17e2}.pdf",
    "\u{17a2}\u{1780}\u{17d2}\u{179f}\u{179a}\u{179f}\u{17b6}\u{179f}\u{17d2}\u{178f}\u{17d2}\u{179a}\u{1781}\u{17d2}\u{1798}\u{17c2}\u{179a}\u{1791}\u{17b8}\u{17e1}\u{17e2}.pdf",
    "\u{1782}\u{17b8}\u{1798}\u{17b8}\u{179c}\u{17b7}\u{1791}\u{17d2}\u{1799}\u{17b6}\u{1790}\u{17d2}\u{1793}\u{17b6}\u{1780}\u{17cb}\u{1791}\u{17b8}\u{17e1}\u{17e2}.pdf",
    "\u{1787}\u{17b8}\u{179c}\u{179c}\u{17b7}\u{1791}\u{17d2}\u{1799}\u{17b6}\u{1790}\u{17d2}\u{1793}\u{17b6}\u{1780}\u{17cb}\u{1791}\u{17b8}\u{17e1}\u{17e2}.pdf",
];

// A Khmer cluster shapes to about 1.3 cells in Noto Sans Khmer beside a 0.6 em digit.
fn shaped(unit: &str) -> usize {
    unit_cells(unit) * if unit.is_ascii() { 64 } else { 83 }
}

const SHAPED: Widths<'static> = Widths {
    cell: 64,
    of: &shaped,
};

#[test]
fn issue_805_khmer_names_break_at_their_word_spaces() {
    for (name, first) in KHMER.into_iter().zip([
        "\u{1795}\u{17c2}\u{1793}\u{178a}\u{17b8} \u{1793}\u{17b7}\u{1784}\u{200b}\u{1794}\u{179a}\u{17b7}\u{179f}\u{17d2}\u{1790}\u{17b6}\u{1793}\u{200b}\u{179c}\u{17b7}\u{1791}\u{17d2}\u{1799}\u{17b6}\u{200b}",
        "\u{1782}\u{178e}\u{17b7}\u{178f}\u{179c}\u{17b7}\u{1791}\u{17d2}\u{1799}\u{17b6}\u{200b}\u{1780}\u{17c6}\u{179a}\u{17b7}\u{178f}\u{1781}\u{17d2}\u{1796}\u{179f}\u{17cb}\u{200b}",
        "\u{1782}\u{178e}\u{17b7}\u{178f}\u{179c}\u{17b7}\u{1791}\u{17d2}\u{1799}\u{17b6}\u{200b}\u{1780}\u{17c6}\u{179a}\u{17b7}\u{178f}\u{200b}\u{1798}\u{17bc}\u{179b}\u{178a}\u{17d2}\u{178b}\u{17b6}\u{1793}\u{200b}",
    ]) {
        assert_eq!(
            grid_caption(name, 16., 2.),
            format!("{first}\n{}", &name[first.len()..])
        );
    }
    // Fourteen and thirteen cells: marks and subscripts take none, so these three stay on one line.
    for name in &KHMER[3..] {
        assert_eq!(grid_caption(name, 16., 2.), *name);
    }
    assert_eq!(last_line_cells(KHMER[3]), 14);
    assert_eq!(last_line_cells(&grid_caption(KHMER[0], 16., 2.)), 9);
}

#[test]
fn issue_805_a_name_with_no_break_keeps_its_number_beside_the_extension() {
    let number = "\u{17e1}\u{17e2}.pdf";
    // Twelve cells reach into the extension, nine end on its dot and eight between the digits.
    for per in [12., 9., 8.] {
        let stem = KHMER[4].strip_suffix(number).unwrap();
        assert_eq!(
            grid_caption(KHMER[4], per, 2.),
            format!("{stem}\n{number}"),
            "{per}"
        );
    }
    // With no number the extension moves down whole, its dot first.
    assert_eq!(
        grid_caption("\u{1780}\u{1781}\u{1782}\u{1783}\u{1784}.pdf", 6., 2.),
        "\u{1780}\u{1781}\u{1782}\u{1783}\u{1784}\n.pdf"
    );
    // A Latin name keeps the cut it always had.
    assert_eq!(
        grid_caption("abcdefghijklmno.pdf", 16., 2.),
        "abcdefghijklmno.\npdf"
    );
}

#[test]
fn issue_805_no_width_cuts_a_cluster_or_elides_a_name_that_fits() {
    for name in KHMER {
        let whole: Vec<&str> = name.graphemes(true).collect();
        for (widths, per) in [CELLS, SHAPED]
            .into_iter()
            .flat_map(|widths| (4..24).map(move |per| (Widths { ..widths }, per)))
        {
            let room = per * widths.cell;
            let shown = caption(name, per as f64, 2., false, &widths).0;
            let measure = |text: &str| text.graphemes(true).map(widths.of).sum::<usize>();
            let lines: Vec<&str> = shown.split('\n').collect();
            assert!(lines.len() <= 2, "{shown:?}");
            for line in &lines {
                assert!(measure(line) <= room, "{shown:?} passes {per} cells");
                assert!(per < 8 || !line.ends_with('.'), "{shown:?} at {per}");
                for unit in line.graphemes(true) {
                    assert!(whole.contains(&unit) || unit == ELLIPSIS, "{shown:?}");
                }
            }
            // One cluster is all a line can waste at its end.
            if measure(name) + 2 * widths.cell <= 2 * room {
                assert_eq!(lines.concat(), name, "{per} cells hold it whole");
            }
            for query in [
                "\u{1791}\u{17b8}",
                "\u{17e1}\u{17e2}",
                ".pdf",
                "\u{200b}",
                "\u{17d2}",
            ] {
                for mark in caption_marks(&shown, query) {
                    let line = lines[mark.line];
                    assert!(line.get(mark.run.clone()).is_some(), "{mark:?} in {line:?}");
                    assert!(mark.run.end <= mark.centred && line.is_char_boundary(mark.centred));
                }
            }
        }
        for cells in 0..30 {
            for drawn in [
                crate::row::middle_elide(name, cells),
                crate::row::right_elide(name, cells),
            ] {
                assert!(crate::row::cell_count(&drawn) <= cells.max(1), "{drawn:?}");
                for unit in drawn.graphemes(true) {
                    assert!(whole.contains(&unit) || unit == ELLIPSIS, "{drawn:?}");
                }
            }
        }
    }
}
