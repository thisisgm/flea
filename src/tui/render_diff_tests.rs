use super::*;
use crate::tui::{
    keymap::Map,
    look,
    model::{Deletion, Model},
    render::frame_tests::{entry, model as fixture_model},
    theme::Theme,
};

#[path = "render_diff_terminal.rs"]
mod terminal;
use terminal::Terminal;

fn listing_model(count: usize, columns: usize, lines: usize) -> Model {
    let mut m = fixture_model();
    m.rows.clear();
    m.folder_sizes.clear();
    m.preview_visible = false;
    m.columns = columns;
    m.height = layout::body_height(lines);
    for i in 0..count {
        m.rows
            .insert(i, entry(&format!("item-{i:04}.txt"), false, 128 + i));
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
        .expect("render into a byte buffer");
    (painted, String::from_utf8(out).expect("TUI frame is UTF-8"))
}

// Sample input: "\x1b[2;1Hx\x1b[2;5Hy\x1b[3;1Hz" counts rows 2 and 3 once.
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

fn assert_incremental(stream: &str, label: &str) {
    let moves = count_row_moves(stream);
    assert!(
        !moves.is_empty() && moves.len() < 31,
        "{label} drew rows {moves:?}"
    );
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
    let theme = Theme::with_ground(
        "background='#1c120d'\nforeground='#c6b395'\naccent='#d28a41'\nmuted='#68544b'",
        crate::tui::theme::Depth::Truecolor,
        true,
    );
    assert_eq!(theme.background, "\x1b[48;2;28;18;13m");
    let map = Map::load();
    let now = Instant::now();
    let mut m = fixture_model();
    let mut screen = Screen::new();
    let mut term = Terminal::new(130, 31);

    let check =
        |label: &str, m: &Model, screen: &mut Screen, term: &mut Terminal, c: usize, l: usize| {
            if (term.columns, term.lines) != (c, l) {
                *term = Terminal::new(c, l);
            }
            let (_, diff_str) = draw_bytes(screen, m, &theme, &map, c, l, now);
            term.apply(&diff_str);
            let full = look::frame_at(
                m,
                &theme,
                &map,
                TerminalSize {
                    columns: c,
                    lines: l,
                },
                Duration::ZERO,
                now,
            );
            let mut expected = Terminal::new(c, l);
            expected.apply(&cells::visual::frame(&full));
            term.assert_matches(&expected, label);
            diff_str
        };
    check("initial", &m, &mut screen, &mut term, 130, 31);
    m.preview_visible = !m.preview_visible;
    let toggle = check("preview-toggle", &m, &mut screen, &mut term, 130, 31);
    let rows = count_row_moves(&toggle);
    assert_incremental(&toggle, "preview toggle");
    assert!(rows.contains(&2) && rows.contains(&30), "both rules redraw");
    term.assert_ground(1, [28, 18, 13]);
    term.assert_ground(29, [28, 18, 13]);
    m.preview_visible = !m.preview_visible;
    check("preview-restored", &m, &mut screen, &mut term, 130, 31);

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
    m.deletion = Some(Deletion {
        token: 1,
        count: 1,
        ..Default::default()
    });
    check("delete-open", &m, &mut screen, &mut term, 130, 31);
    m.deletion = None;
    check("delete-close", &m, &mut screen, &mut term, 130, 31);
    m.quicklook = true;
    check("quicklook-open", &m, &mut screen, &mut term, 130, 31);
    m.quicklook = false;
    check("quicklook-close", &m, &mut screen, &mut term, 130, 31);
    m.properties = Some(vec![("Path".into(), "/files/old.txt".into())]);
    assert_incremental(
        &check("properties-open", &m, &mut screen, &mut term, 130, 31),
        "properties open",
    );
    m.properties = None;
    check("properties-close", &m, &mut screen, &mut term, 130, 31);

    use crate::tui::{combine, convert, print, wire};
    let (mut wire, reader) = wire::echo_wire();
    m.rows.insert(7, entry("photo.png", false, 99));
    m.rows.insert(8, entry("sunset.jpg", false, 99));
    m.cursor = 7;
    m.selected = [7, 8].into_iter().collect();
    m.remember_selection();
    combine::open(&mut m, &mut wire, false).expect("open Combine Images");
    let card = m
        .combining
        .card
        .as_mut()
        .expect("Combine Images card opened");
    card.paths = vec!["/files/photo.png".into(), "/files/sunset.jpg".into()];
    check("combine-open", &m, &mut screen, &mut term, 130, 31);
    m.combining.card.as_mut().expect("card remains open").focus = 0;
    assert_incremental(
        &check("combine-focus", &m, &mut screen, &mut term, 130, 31),
        "combine focus",
    );
    m.combining.card = None;
    m.selected.clear();
    check("combine-close", &m, &mut screen, &mut term, 130, 31);

    convert::open(&mut m, &mut wire, false).expect("open Convert");
    m.converting
        .card
        .as_mut()
        .expect("Convert card opened")
        .paths = vec!["/files/photo.png".into()];
    check("convert-open", &m, &mut screen, &mut term, 130, 31);
    m.converting
        .card
        .as_mut()
        .expect("card remains open")
        .choice = 1;
    assert_incremental(
        &check("convert-choice", &m, &mut screen, &mut term, 130, 31),
        "convert choice",
    );
    m.converting.card = None;
    check("convert-close", &m, &mut screen, &mut term, 130, 31);

    m.rows.insert(7, entry("report.pdf", false, 99));
    print::open(&mut m, &mut wire, false).expect("open Print");
    m.printing.card.as_mut().expect("Print card opened").paths = vec!["/files/report.pdf".into()];
    check("print-open", &m, &mut screen, &mut term, 130, 31);
    m.printing.card.as_mut().expect("card remains open").copies = "2".into();
    assert_incremental(
        &check("print-copies", &m, &mut screen, &mut term, 130, 31),
        "print copies",
    );
    m.printing.card = None;
    check("print-close", &m, &mut screen, &mut term, 130, 31);
    wire::finish(wire, reader);

    check("small-term", &m, &mut screen, &mut term, 11, 4);
    check("small-noop", &m, &mut screen, &mut term, 11, 4);
    m.columns = 100;
    m.height = layout::body_height(26);
    check("resize-100x26", &m, &mut screen, &mut term, 100, 26);
    screen.invalidate();
    check("after-invalidate", &m, &mut screen, &mut term, 100, 26);
}

#[test]
fn mono_combine_tiles_match_full_redraw_when_focus_moves_and_card_closes() {
    use crate::tui::{combine, graphics::Protocol, theme::Depth, wire};

    let mut m = fixture_model();
    m.capabilities.graphics = Protocol::None;
    m.rows.insert(7, entry("photo.png", false, 99));
    m.rows.insert(8, entry("sunset.jpg", false, 99));
    m.selected = [7, 8].into_iter().collect();
    m.remember_selection();
    let theme = Theme::with_ground("", Depth::Mono, false);
    let map = Map::load();
    let now = Instant::now();
    let (mut screen, mut term) = (Screen::new(), Terminal::new(130, 31));
    term.apply(&draw_bytes(&mut screen, &m, &theme, &map, 130, 31, now).1);
    let mut check = |m: &Model, label: &str| {
        let (_, diff) = draw_bytes(&mut screen, m, &theme, &map, 130, 31, now);
        assert!(screen.prev_full.is_empty());
        assert_incremental(&diff, label);
        term.apply(&diff);
        let full = super::super::frame_at(m, &theme, &map, 130, 31, Duration::ZERO, now);
        let mut expected = Terminal::new(130, 31);
        expected.apply(&cells::visual::frame(&full));
        term.assert_matches(&expected, label);
    };
    let (mut wire, reader) = wire::echo_wire();
    combine::open(&mut m, &mut wire, false).expect("open Combine Images");
    wire::finish(wire, reader);
    let card = m.combining.card.as_mut().expect("card opened");
    card.paths = vec!["/files/photo.png".into(), "/files/sunset.jpg".into()];
    card.sizes = vec![(100, 100); 2];
    card.focus = 0;
    assert_eq!(combine::geometry(&m).tiles.len(), 2);
    check(&m, "first tile focused");
    m.combining.card.as_mut().expect("card is open").image = 1;
    check(&m, "second tile focused");
    m.combining.card = None;
    check(&m, "card closed");
}

#[test]
fn identical_unroutable_overlay_skips_until_it_changes_or_is_invalidated() {
    let mut m = listing_model(40, 120, 40);
    m.deletion = Some(Deletion {
        token: 1,
        count: 1,
        ..Default::default()
    });
    let theme = Theme::from_text("");
    let map = Map::load();
    let now = Instant::now();
    let mut screen = Screen::new();

    // The card uses the model's tall geometry and falls below this short terminal.
    let (painted, first) = draw_bytes(&mut screen, &m, &theme, &map, 120, 10, now);
    assert!(painted);
    assert!(count_row_moves(&first).last().is_some_and(|&row| row > 10));
    assert!(!screen.prev_full.is_empty());
    let (painted, same) = draw_bytes(&mut screen, &m, &theme, &map, 120, 10, now);
    assert!(!painted);
    assert!(same.is_empty());

    m.deletion.as_mut().expect("delete card is open").count = 2;
    let (painted, changed) = draw_bytes(&mut screen, &m, &theme, &map, 120, 10, now);
    assert!(painted);
    assert_ne!(changed, first);

    screen.invalidate();
    let (painted, redrawn) = draw_bytes(&mut screen, &m, &theme, &map, 120, 10, now);
    assert!(painted);
    assert_eq!(redrawn, changed);

    m.deletion = None;
    let (painted, restored) = draw_bytes(&mut screen, &m, &theme, &map, 120, 10, now);
    assert!(painted);
    assert_eq!(count_row_moves(&restored).len(), 10);
}

#[test]
fn clearing_sixel_forces_unchanged_preview_rows_to_redraw() {
    use crate::tui::graphics::{Graphics, Protocol};

    let m = fixture_model();
    let theme = Theme::from_text("");
    let map = Map::load();
    let now = Instant::now();
    let mut screen = Screen::new();
    let mut graphics = Graphics::new();
    graphics.protocol = Protocol::Sixel;
    graphics.bytes = b"\x1bPq~\x1b\\".to_vec();

    assert!(draw_bytes(&mut screen, &m, &theme, &map, 130, 31, now).0);
    assert!(!draw_bytes(&mut screen, &m, &theme, &map, 130, 31, now).0);
    graphics.clear();
    graphics.invalidate_sixel(None, None, &mut screen);
    let (painted, redrawn) = draw_bytes(&mut screen, &m, &theme, &map, 130, 31, now);
    assert!(painted);
    assert_eq!(count_row_moves(&redrawn).len(), 31);
    graphics.clear();
    graphics.invalidate_sixel(None, None, &mut screen);
    assert!(!draw_bytes(&mut screen, &m, &theme, &map, 130, 31, now).0);

    let place = Some((81, 6, true));
    graphics.invalidate_sixel(place, None, &mut screen);
    let (painted, suppressed) = draw_bytes(&mut screen, &m, &theme, &map, 130, 31, now);
    assert!(painted);
    assert_eq!(count_row_moves(&suppressed).len(), 31);
}
