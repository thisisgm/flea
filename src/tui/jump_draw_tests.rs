// How the Go to suggestions paint: their rule, the footer rule under them, the path, its source and the prompt's ghost.
use super::*;
use crate::tui::{cells::text_width, layout};

const DARK: &str = "foreground='#a9b1d6'\nbackground='#1a1b26'\naccent='#7aa2f7'\n";
const LIGHT: &str = "foreground='#4c4f69'\nbackground='#eff1f5'\naccent='#1e66f5'\n";
const LONG: &str = "/srv/clients/northwind-trading/2026/brand-refresh/project-final-deliverables";

// One folder from each backend source, all matching "project".
fn open_go_to(m: &mut Model, w: &mut Wire) {
    let id = count(&start_go_to(m, w), "id");
    m.jump.recent_rx = None;
    let line = format!(
        r#"{{"t":"jumped","id":{id},"favourites":["/srv/project-place/"],"zoxide":["/srv/work/project-one","{LONG}"],"recent":["/srv/project-late"],"frecency":{{}}}}"#
    );
    m.receive(parse(&line).unwrap(), w).unwrap();
}

fn grid(m: &Model, columns: usize, lines: usize) -> Vec<String> {
    frame_tests::grid(
        &render::frame(
            m,
            &Theme::from_text(DARK),
            &Map::load(),
            columns,
            lines,
            Duration::ZERO,
        ),
        columns,
        lines,
    )
}

fn painted(m: &Model, theme: &Theme, columns: usize, name: &str) -> String {
    let mut rows = vec![String::new(); 24];
    assert!(super::super::draw(m, theme, columns, 24, &mut rows) > 0);
    rows.into_iter()
        .find(|row| frame_tests::plain(row).contains(name))
        .expect("the folder has a row")
}

fn rule(m: &Model, columns: usize) -> String {
    frame_tests::plain(&layout::rule_for(m, columns, true, &Theme::from_text(DARK)))
}

#[test]
fn the_list_closes_the_dividers_above_it_and_leaves_the_footer_rule_plain() {
    let (mut w, reader) = echo_wire();
    let mut m = frame_tests::model();
    // More rows than any body here, so the list always lies over a full listing.
    for index in 0..60 {
        m.rows.insert(
            index,
            frame_tests::entry(&format!("file-{index:02}.txt"), false, 99),
        );
    }
    m.total = 60;
    m.height = 60;
    for (columns, lines) in [(120, 36), (80, 24), (56, 18), (40, 6)] {
        let joined = rule(&m, columns);
        assert_eq!(joined.matches('┴').count(), 2);
        assert_eq!(
            grid(&m, columns, lines)[lines - 2],
            joined,
            "{columns}x{lines} before Go to opens"
        );
        open_go_to(&mut m, &mut w);
        let shown = grid(&m, columns, lines);
        let at = shown
            .iter()
            .position(|row| *row == joined)
            .expect("the list has a rule of its own");
        let listed = lines - 2 - at - 1;
        assert!(
            shown[at + 1..lines - 2]
                .iter()
                .all(|row| row.contains("project")),
            "{shown:#?}"
        );
        assert_eq!(
            listed,
            4.min(((lines - 4) / 2 - 1).max(1)),
            "{columns}x{lines} shares half the body"
        );
        if at > 2 {
            assert!(
                shown[at - 1].contains("file-") && shown[at - 1].matches('│').count() == 2,
                "{}",
                shown[at - 1]
            );
        }
        assert_eq!(
            shown[lines - 2],
            "─".repeat(columns),
            "{columns}x{lines} footer rule"
        );
        type_line(&mut m, &mut w, "qqqqqqqq");
        assert!(m.jump.suggestions.is_empty());
        assert_eq!(
            grid(&m, columns, lines)[lines - 2],
            joined,
            "{columns}x{lines} without a match"
        );
        press(&mut m, &mut w, Key::named("Escape", ""));
        assert_eq!(
            grid(&m, columns, lines)[lines - 2],
            joined,
            "{columns}x{lines} after Go to closes"
        );
    }
    finish(w, reader);
}

#[test]
fn a_long_path_shortens_its_parent_first_and_keeps_a_right_margin() {
    let (mut w, reader) = echo_wire();
    let mut m = frame_tests::model();
    open_go_to(&mut m, &mut w);
    let theme = Theme::from_text(DARK);
    for columns in [76, 60, 56, 40, 30] {
        let row = frame_tests::plain(&painted(&m, &theme, columns, "project-final"));
        assert_eq!(text_width(&row), columns);
        assert!(
            row.ends_with("…/project-final-deliverables "),
            "{columns}: {row:?}"
        );
    }
    let row = frame_tests::plain(&painted(&m, &theme, 20, "project-final"));
    assert_eq!(
        row, " project-final-del… ",
        "only a name wider than the row is cut"
    );
    finish(w, reader);
}

// Waits for the folder read behind the ghost.
fn land(m: &mut Model) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while m.completion.is_empty() && Instant::now() < deadline {
        crate::tui::completion::land(m);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_ghost_hides_while_a_suggestion_is_highlighted() {
    let d = TestDir::new("tui-jump-ghost");
    d.dir("project-local");
    let (mut w, reader) = echo_wire();
    let mut m = Model::new(d.path().into(), &Json::Null);
    open_go_to(&mut m, &mut w);
    type_line(&mut m, &mut w, "project");
    land(&mut m);
    let prompt = |m: &Model| grid(m, 80, 24).pop().unwrap();
    assert!(prompt(&m).contains("project-local/"), "{}", prompt(&m));
    press(&mut m, &mut w, Key::named("Down", ""));
    press(&mut m, &mut w, Key::named("Down", ""));
    assert!(m.jump.cursor.is_some());
    assert!(
        prompt(&m).contains("project") && !prompt(&m).contains("-local"),
        "{}",
        prompt(&m)
    );
    type_line(&mut m, &mut w, "-");
    assert_eq!(m.jump.cursor, None);
    land(&mut m);
    assert!(prompt(&m).contains("project-local/"), "{}", prompt(&m));
    finish(w, reader);
}

#[test]
fn a_wide_row_names_its_source_and_a_narrow_row_keeps_the_path_alone() {
    let (mut w, reader) = echo_wire();
    let mut m = Model::new("/srv".into(), &Json::Null);
    m.i18n = frame_tests::model().i18n;
    open_go_to(&mut m, &mut w);
    m.completion = "project-local/".into();
    m.editor = Some(Editor::new("path", "project".into(), m.path.clone()));
    super::refresh(&mut m);
    let theme = Theme::from_text(DARK);
    let line = |columns: usize, name: &str| frame_tests::plain(&painted(&m, &theme, columns, name));
    for (name, source) in [
        (" project-local ", "local"),
        (" /srv/project-place ", "places"),
        (" /srv/work/project-one ", "zoxide"),
        (" /srv/project-late ", "recent"),
    ] {
        let wide = line(120, name);
        assert!(
            wide.starts_with(name) && wide.ends_with(&format!("  {source} ")),
            "{wide:?}"
        );
        assert_eq!(text_width(&wide), 120);
        let narrow = line(56, name);
        assert_eq!(
            narrow.trim_end(),
            name.trim_end(),
            "no source on a narrow terminal"
        );
        assert_eq!(text_width(&narrow), 56);
    }
    assert!(line(120, "project-final").ends_with("  zoxide "));
    assert_eq!(
        line(80, "project-final").trim_end(),
        format!(" {LONG}"),
        "a path that needs the room takes it"
    );
    finish(w, reader);
}

#[test]
fn the_parent_is_quiet_only_where_its_ink_stays_readable() {
    let (mut w, reader) = echo_wire();
    let mut m = frame_tests::model();
    open_go_to(&mut m, &mut w);
    let at = m
        .jump
        .suggestions
        .iter()
        .position(|row| row.path.ends_with("project-one"));
    for (depth, text) in [
        (Depth::Truecolor, DARK),
        (Depth::Truecolor, LIGHT),
        (Depth::Indexed, DARK),
        (Depth::Sixteen, DARK),
    ] {
        let theme = Theme::with_depth(text, depth);
        let bold = format!(
            "{}/srv/work/{}\x1b[1mproject-one",
            theme.foreground, theme.foreground
        );
        m.jump.cursor = None;
        let plain = painted(&m, &theme, 120, "project-one");
        let quiet = format!("{}/srv/work/{}project-one", theme.muted, theme.foreground);
        assert!(
            plain.contains(if depth == Depth::Sixteen {
                &bold
            } else {
                &quiet
            }),
            "{depth:?} {plain:?}"
        );
        assert!(
            !plain.contains(&format!("{} ", theme.muted)),
            "no ink is set for a blank cell"
        );
        m.jump.cursor = at;
        let lifted = painted(&m, &theme, 120, "project-one");
        assert!(
            lifted.contains(&bold)
                && !lifted.contains(&theme.meta)
                && !lifted.contains(&theme.muted),
            "{depth:?} {lifted:?}"
        );
    }
    finish(w, reader);
}
