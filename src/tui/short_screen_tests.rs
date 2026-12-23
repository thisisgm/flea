//! Overlays and the header on the smallest screens the interface draws, 12 columns by 5 rows and up.
use super::*;
use crate::tui::render::frame_tests::{grid, plain};

// Sample input: "\x1b[4;12Hx" answers row 4, 1-based; a colour code is no move.
fn lowest_row(stream: &str) -> usize {
    stream
        .split("\x1b[")
        .filter_map(|part| part.split_once('H')?.0.split_once(';'))
        .filter_map(|(row, column)| column.parse::<usize>().ok().and(row.parse().ok()))
        .max()
        .unwrap_or(1)
}
fn overlay(kind: &str) -> Model {
    let mut m = if matches!(kind, "print" | "convert" | "combine") { opened(kind) } else { model() };
    match kind {
        "delete" => m.deletion = Some(Deletion { token: 1, count: 1, ..Default::default() }),
        "properties" => m.properties = Some(vec![("Path".into(), "/fx/v/work/notes.txt".into()); 6]),
        "sheet" => m.sheet = true,
        "print" => m.printing.card.as_mut().unwrap().dropdown = false,
        _ => {}
    }
    m
}

#[test]
fn every_card_keeps_its_borders_and_buttons_on_a_short_screen() {
    let theme = Theme::with_depth(PALETTE, Depth::Truecolor);
    for kind in ["delete", "properties", "sheet", "print", "convert", "combine"] {
        let mut m = overlay(kind);
        for lines in 5..=12 {
            for columns in [12, 13, 20, 29, 30, 44, 80] {
                (m.columns, m.height) = (columns, lines - layout::CHROME_ROWS);
                let stream = frame(&m, &theme);
                let case = format!("{kind} {columns}x{lines}");
                assert!(lowest_row(&stream) <= lines, "{case}: draws below the screen");
                let rows: Vec<Vec<char>> = grid(&stream, columns, lines).iter().map(|row| row.chars().collect()).collect();
                let shown = rows.iter().map(|row| row.iter().collect::<String>()).collect::<Vec<_>>().join("\n");
                let (top, left) = rows.iter().enumerate()
                    .find_map(|(y, row)| Some((y, row.iter().position(|c| *c == '┌')?)))
                    .unwrap_or_else(|| panic!("{case}: no card\n{shown}"));
                let bottom = (top + 1..lines).rev().find(|&y| rows[y].get(left) == Some(&'└')).unwrap_or_else(|| panic!("{case}: no bottom border\n{shown}"));
                let edge: String = rows[bottom][left + 1..].iter().collect();
                let edge = edge.split_once('┘').unwrap_or_else(|| panic!("{case}: broken corner\n{shown}")).0;
                assert!(!edge.is_empty() && edge.chars().all(|c| c == '─'), "{case}: text on the bottom border\n{shown}");
                let right = left + 1 + edge.chars().count();
                for row in &rows[top + 1..bottom] {
                    assert_eq!((row[left], row[right]), ('│', '│'), "{case}: side border\n{shown}");
                }
                if kind != "sheet" {
                    let button = rows[top + 2..bottom].iter().any(|row| row[left + 1..right].contains(&'[') && row[left + 1..right].contains(&']'));
                    assert!(button, "{case}: no button inside the card\n{shown}");
                }
            }
        }
    }
}

#[test]
fn a_full_height_card_keeps_the_blank_row_over_its_buttons() {
    let mut m = overlay("delete");
    (m.columns, m.height) = (80, 27);
    let card = render::cards::delete_card(&m);
    assert_eq!(card.buttons[0].1, card.y + 4 + card.shown);
    assert_eq!(card.height, 4 + card.shown);
}

#[test]
fn the_header_with_tabs_is_exactly_as_wide_as_the_screen() {
    let theme = Theme::with_depth(PALETTE, Depth::Truecolor);
    let mut m = model();
    let tab = Tab { path: "/fx/Docs".into(), cursor: 0, back: Vec::new(), forward: Vec::new() };
    m.tabs.extend([tab.clone(), tab]);
    for sort in ["name", "size", "mtime", "extension"] {
        m.sort = sort.into();
        for current in 0..m.tabs.len() {
            m.tab = current;
            for columns in 12..=60 {
                let row = plain(&layout::header(&m, &theme, columns));
                assert_eq!(crate::tui::cells::text_width(&row), columns, "{sort} tab {current} at {columns}: {row:?}");
            }
        }
    }
}

#[test]
fn sixteen_colours_show_the_overlay_cursor_and_every_border() {
    for ground in ["#1a1b26", "#fbf1c7", "#808080"] {
        let ink = if ground == "#1a1b26" { "#a9b1d6" } else { "#101010" };
        let text = format!("foreground = \"{ink}\"\nbackground = \"{ground}\"\naccent = \"#7aa2f7\"\nurgent = \"#f7768e\"\n");
        let theme = Theme::with_depth(&text, Depth::Sixteen);
        let hidden = super::super::depth::color(ground, false, Depth::Sixteen);
        for theme in [&theme, theme.dim.as_deref().unwrap()] {
            for ink in [&theme.foreground, &theme.muted, &theme.border, &theme.rule, &theme.frame, &theme.track, &theme.unavailable, &theme.unavailable_word] {
                assert_ne!(*ink, hidden, "an ink on {ground} is the ground's own colour");
            }
        }
    }
    let theme = Theme::with_depth(PALETTE, Depth::Sixteen);
    let mut m = menu_model();
    for cursor in 0..2 {
        m.menu_cursor = cursor;
        let rows = menu_layout::entries(&m, &Map::load());
        let p = menu_layout::place(&m, &rows);
        let cells = attributes(&frame(&m, &theme), m.columns, m.height + 4);
        let y = p.y + 1 + cursor - p.top;
        assert!((p.x + 1..=p.x + p.width).all(|x| cells[y][x].reverse), "the menu cursor reads as reverse video");
        assert!(!cells[y + 1][p.x + 1].reverse);
    }
}
