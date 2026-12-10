use super::*;
use crate::tui::{
    keymap::Map,
    look,
    model::{Deletion, Model},
    render::frame_tests::{entry, grid, model as fixture_model},
    theme::Theme,
};

// Stateful terminal cell grid that applies incremental ANSI streams across frames.
struct Terminal {
    columns: usize,
    lines: usize,
    cells: Vec<Vec<String>>,
    x: usize,
    y: usize,
}

impl Terminal {
    fn new(columns: usize, lines: usize) -> Self {
        Self {
            columns,
            lines,
            cells: vec![vec![String::from(" "); columns]; lines],
            x: 0,
            y: 0,
        }
    }

    fn resize(&mut self, columns: usize, lines: usize) {
        self.columns = columns;
        self.lines = lines;
        self.cells = vec![vec![String::from(" "); columns]; lines];
        self.x = 0;
        self.y = 0;
    }

    fn apply(&mut self, stream: &str) {
        let mut chars = stream.chars();
        while let Some(c) = chars.next() {
            if c == '\x1b' && chars.next() == Some('[') {
                let mut args = String::new();
                for code in chars.by_ref() {
                    if ('@'..='~').contains(&code) {
                        if code == 'H' {
                            let mut nums = args
                                .split(';')
                                .map(|s| s.parse::<usize>().unwrap_or(1).saturating_sub(1));
                            self.y = nums.next().unwrap_or(0);
                            self.x = nums.next().unwrap_or(0);
                        } else if code == 'J' && args == "2" {
                            self.cells
                                .iter_mut()
                                .for_each(|row| row.fill(String::from(" ")));
                        }
                        break;
                    }
                    args.push(code);
                }
            } else if self.y < self.lines && self.x < self.columns {
                if matches!(c, '\u{2066}'..='\u{2069}') {
                    continue;
                }
                let width = crate::tui::cells::width(c);
                if width == 0 {
                    if self.x > 0 {
                        self.cells[self.y][self.x - 1].push(c);
                    }
                } else {
                    self.cells[self.y][self.x] = c.to_string();
                    for cell in self.cells[self.y]
                        .iter_mut()
                        .skip(self.x + 1)
                        .take(width - 1)
                    {
                        cell.clear();
                    }
                    self.x += width;
                }
            }
        }
    }

    fn rows(&self) -> Vec<String> {
        self.cells.iter().map(|row| row.concat()).collect()
    }
}

fn listing_model(count: usize, columns: usize, lines: usize) -> Model {
    let mut m = fixture_model();
    m.rows.clear();
    m.folder_sizes.clear();
    m.preview_visible = false;
    m.columns = columns;
    m.height = layout::body_height(lines);
    for i in 0..count {
        m.rows.insert(i, entry(&format!("item-{i:04}.txt"), false, 128 + i));
    }
    m.total = count;
    m.cursor = 0;
    layout::prepare(&mut m);
    m
}

fn draw_bytes(
    screen: &mut Screen,
    m: &Model,
    theme: &Theme,
    map: &Map,
    columns: usize,
    lines: usize,
    now: Instant,
) -> (bool, String) {
    let mut out = Vec::new();
    let painted = screen
        .draw_to(
            m,
            theme,
            map,
            TerminalSize { columns, lines },
            Duration::ZERO,
            now,
            &mut out,
        )
        .unwrap();
    (painted, String::from_utf8(out).unwrap())
}

fn count_row_moves(stream: &str) -> std::collections::BTreeSet<usize> {
    let mut rows = std::collections::BTreeSet::new();
    let bytes = stream.as_bytes();
    let mut pos = 0;
    while pos < bytes.len() {
        if bytes[pos] == 0x1b {
            if let Some((row, len)) = parse_csi_h(&stream[pos..]) {
                rows.insert(row);
                pos += len;
                continue;
            }
        }
        pos += 1;
    }
    rows
}

#[test]
fn first_frame_and_resize_and_invalidate_emit_full_redraw() {
    let m = listing_model(80, 120, 40);
    let theme = Theme::from_text("");
    let map = Map::load();
    let now = Instant::now();
    let mut screen = Screen::new();

    let (painted, first) = draw_bytes(&mut screen, &m, &theme, &map, 120, 40, now);
    assert!(painted);
    assert_eq!(count_row_moves(&first).len(), 40);
    assert!(first.ends_with("\x1b[0m"));

    let (painted, resized) = draw_bytes(&mut screen, &m, &theme, &map, 100, 30, now);
    assert!(painted);
    assert_eq!(count_row_moves(&resized).len(), 30);

    screen.invalidate();
    let (painted, inv) = draw_bytes(&mut screen, &m, &theme, &map, 100, 30, now);
    assert!(painted);
    assert_eq!(count_row_moves(&inv).len(), 30);
}

#[test]
fn cursor_step_in_40_row_viewport_emits_only_two_changed_rows_and_cuts_bytes_over_80_pct() {
    let mut m = listing_model(100, 120, 40);
    let theme = Theme::from_text("");
    let map = Map::load();
    let now = Instant::now();
    let mut screen = Screen::new();

    let (painted, first) = draw_bytes(&mut screen, &m, &theme, &map, 120, 40, now);
    assert!(painted);
    let full_bytes = first.len();

    m.cursor = 1;
    let (painted, step) = draw_bytes(&mut screen, &m, &theme, &map, 120, 40, now);
    assert!(painted);
    assert_eq!(
        count_row_moves(&step),
        [3usize, 4usize].into_iter().collect(),
        "only old cursor row (3) and new cursor row (4) should redraw"
    );
    assert!(
        step.len() * 5 < full_bytes,
        "diff bytes ({}) must cut full frame bytes ({full_bytes}) by >80%",
        step.len()
    );
}

#[test]
fn identical_rerender_is_a_zero_byte_noop() {
    let m = listing_model(40, 120, 40);
    let theme = Theme::from_text("");
    let map = Map::load();
    let now = Instant::now();
    let mut screen = Screen::new();

    assert!(draw_bytes(&mut screen, &m, &theme, &map, 120, 40, now).0);
    let (painted, second) = draw_bytes(&mut screen, &m, &theme, &map, 120, 40, now);
    assert!(!painted);
    assert!(second.is_empty());
}

#[test]
fn multi_step_diff_matches_full_redraw_cell_grid_across_navigation_search_overlays_and_resize() {
    let theme = Theme::from_text(
        "background='#1c120d'\nforeground='#c6b395'\naccent='#d28a41'\nmuted='#68544b'",
    );
    let map = Map::load();
    let now = Instant::now();
    let mut m = fixture_model();
    let mut screen = Screen::new();
    let mut term = Terminal::new(130, 31);

    let check = |label: &str, m: &Model, screen: &mut Screen, term: &mut Terminal, c: usize, l: usize| {
        if (term.columns, term.lines) != (c, l) {
            term.resize(c, l);
        }
        let (_, diff_str) = draw_bytes(screen, m, &theme, &map, c, l, now);
        term.apply(&diff_str);
        let full = look::frame_at(m, &theme, &map, TerminalSize { columns: c, lines: l }, Duration::ZERO, now);
        let expected = grid(&cells::visual::frame(&full), c, l);
        assert_eq!(term.rows(), expected, "cell grid mismatch at step: {label}");
    };

    check("initial", &m, &mut screen, &mut term, 130, 31);
    m.cursor = 8;
    check("cursor-down", &m, &mut screen, &mut term, 130, 31);
    m.cursor = 2;
    check("cursor-up", &m, &mut screen, &mut term, 130, 31);
    m.selected.insert(2);
    check("mark-row", &m, &mut screen, &mut term, 130, 31);
    m.filter = "o".into();
    check("filter-on", &m, &mut screen, &mut term, 130, 31);
    m.filter.clear();
    check("filter-off", &m, &mut screen, &mut term, 130, 31);
    m.menu = true;
    check("menu-open", &m, &mut screen, &mut term, 130, 31);
    m.menu = false;
    check("menu-close", &m, &mut screen, &mut term, 130, 31);
    m.sheet = true;
    check("sheet-open", &m, &mut screen, &mut term, 130, 31);
    m.sheet = false;
    check("sheet-close", &m, &mut screen, &mut term, 130, 31);
    m.deletion = Some(Deletion { token: 1, count: 1, ..Default::default() });
    check("delete-open", &m, &mut screen, &mut term, 130, 31);
    m.deletion = None;
    check("delete-close", &m, &mut screen, &mut term, 130, 31);
    m.quicklook = true;
    check("quicklook-open", &m, &mut screen, &mut term, 130, 31);
    m.quicklook = false;
    check("quicklook-close", &m, &mut screen, &mut term, 130, 31);
    check("small-term", &m, &mut screen, &mut term, 11, 4);
    check("small-noop", &m, &mut screen, &mut term, 11, 4);
    m.columns = 100;
    m.height = layout::body_height(26);
    check("resize-100x26", &m, &mut screen, &mut term, 100, 26);
    screen.invalidate();
    check("after-invalidate", &m, &mut screen, &mut term, 100, 26);
}
