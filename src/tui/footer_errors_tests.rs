use crate::tui::render::frame_tests;
use std::time::Duration;

#[test]
fn a_successful_redo_replaces_the_previous_undo_error() {
    use crate::jsondoc::parse;
    use crate::tui::wire::{echo_wire, finish};

    let mut model = frame_tests::model();
    let (mut wire, reader) = echo_wire();
    model.fail("undo: there is nothing to undo".into());
    model.receive(parse(r#"{"t":"undone","ok":false}"#).unwrap(), &mut wire).unwrap();
    assert!(!model.error.is_empty());
    model.receive(parse(r#"{"t":"redone","ok":true,"op":"mkdir","note":"Some items remain."}"#).unwrap(), &mut wire).unwrap();
    assert_eq!(model.error, "Some items remain.");
    assert!(model.message.starts_with("Redid"), "{}", model.message);
    assert!(model.errors.is_empty());
    finish(wire, reader);
}

// GM 2026-10-20: an error clears on its own after the error time, and the next queued error then takes its own full time.
#[test]
fn a_footer_error_clears_on_its_own_after_the_error_time() {
    let mut m = frame_tests::model();
    let at = std::time::Instant::now();
    m.fail("Preview could not be shown".into());
    m.fail("Second".into());
    m.expire_message(at + Duration::from_secs(7));
    assert_eq!(m.error, "Preview could not be shown");
    m.expire_message(at + Duration::from_secs(9));
    assert_eq!(m.error, "Second", "the error stayed past the error time");
    m.expire_message(at + Duration::from_secs(16));
    assert_eq!(m.error, "Second", "the next error gets its own full time");
    m.expire_message(at + Duration::from_secs(17));
    assert!(m.error.is_empty());
}
// A retry that fails with the same words is read for the full error time again.
#[test]
fn a_retry_that_fails_again_is_read_for_the_full_error_time() {
    let mut m = frame_tests::model();
    m.fail("Denied".into());
    m.error_at = m.error_at.checked_sub(Duration::from_secs(7)).unwrap();
    m.fail("Denied".into());
    m.expire_message(std::time::Instant::now() + Duration::from_secs(2));
    assert_eq!(
        m.error, "Denied",
        "the retry's failure cleared on the first one's clock"
    );
}

// Expiration must advance the semantic label together with its rendered footer string.
#[test]
fn expiry_preserves_the_next_errors_semantic_projection() {
    use crate::tui::words::Text;
    let mut m = frame_tests::model();
    m.fail_text(Text::Key("menu.loading"));
    m.fail_text(Text::Key("pane.unavailable"));
    m.expire_message(m.error_at + super::ERROR_TIME + Duration::from_secs(1));
    m.error = "stale projection".into();
    m.words.refresh(
        &m.i18n,
        &mut m.message,
        &mut m.error,
        &mut m.errors,
        &mut m.transfer,
    );
    assert_eq!(m.error, m.i18n.tr("pane.unavailable"));
}

// Removing a queued preview failure must not shift the following operation's semantic label.
#[test]
fn preview_retraction_preserves_the_remaining_queue_projection() {
    use crate::tui::words::Text;
    let mut m = frame_tests::model();
    m.fail_text(Text::Key("menu.loading"));
    m.fail_preview(Text::Key("tui.preview.no_pixels"));
    m.fail_text(Text::Key("pane.unavailable"));
    m.retract_preview_errors(true);
    m.dismiss_error();
    m.error = "stale projection".into();
    m.words.refresh(
        &m.i18n,
        &mut m.message,
        &mut m.error,
        &mut m.errors,
        &mut m.transfer,
    );
    assert_eq!(m.error, m.i18n.tr("pane.unavailable"));
    assert!(m.errors.is_empty());
}

// An Undo that left a file hidden says where. The footer has one row, so the whole text stands above it, on any width.
#[test]
fn an_error_with_a_path_is_readable_at_every_width() {
    use crate::tui::{keymap::Map, render, theme::Theme};
    let path = format!("/home/user/{}/.flea-bulk-28430-0-1", "a long folder name/".repeat(6));
    let mut m = frame_tests::model();
    m.fail(format!("undo: already exists\nfiles may remain under hidden names:\n{path}"));
    let (theme, map) = (Theme::from_text(""), Map::load());
    for (columns, lines) in [(80, 24), (40, 24), (240, 24)] {
        let text = render::frame(&m, &theme, &map, columns, lines, Duration::ZERO);
        let rows = frame_tests::grid(&text, columns, lines);
        let first = rows.iter().position(|row| row.trim() == "undo: already exists").unwrap();
        assert_eq!(rows[first + 1].trim(), "files may remain under hidden names:");
        let shown: String = rows[first + 2..lines - 2].iter().map(|row| row[1..row.len() - 1].to_owned()).collect();
        assert_eq!(shown.trim_end(), path, "{columns}");
        assert!(!rows[lines - 1].contains("undo"), "{}", rows[lines - 1]);
    }
    // A window too low for all of it keeps the end, which is the name.
    let text = render::frame(&m, &theme, &map, 40, 6, Duration::ZERO);
    assert!(text.contains("28430-0-1"));
    m.dismiss_error();
    m.fail("Denied".into());
    let text = render::frame(&m, &theme, &map, 80, 24, Duration::ZERO);
    assert!(frame_tests::grid(&text, 80, 24)[23].contains("Denied"));
}

// Quick Look covers the rows above the footer, and the error would be gone before the card is closed.
#[test]
fn an_error_of_several_rows_stands_over_quick_look() {
    use crate::tui::{keymap::Map, render::{self, DrawInput, TerminalSize}, theme::Theme};
    let mut m = frame_tests::model();
    m.quicklook = true;
    m.fail("undo: already exists\nfiles may remain under hidden names:\n/data/.flea-bulk-7-0-1".into());
    let (theme, map, now) = (Theme::from_text(""), Map::load(), std::time::Instant::now());
    let draw = |m: &crate::tui::model::Model, screen: &mut render::Screen| {
        let mut out = Vec::new();
        let size = TerminalSize { columns: 130, lines: 31 };
        screen.draw_input(DrawInput { m, theme: &theme, map: &map, size, elapsed: Duration::ZERO, now }, &mut out).unwrap();
        frame_tests::grid(&String::from_utf8(out).unwrap(), 130, 31)
    };
    let rows = draw(&m, &mut render::Screen::new());
    let said: Vec<_> = rows[26..29].iter().map(|row| row.trim()).collect();
    assert_eq!(said, ["undo: already exists", "files may remain under hidden names:", "/data/.flea-bulk-7-0-1"]);
    m.dismiss_error();
    let rows = draw(&m, &mut render::Screen::new());
    assert!(rows[28].contains('\u{2500}') && !rows.concat().contains("hidden names"), "{}", rows[28]);
}

#[test]
fn refused_undo_progress_is_localized_in_the_terminal_footer() {
    use crate::backend::testdir::TestDir;
    use crate::i18n::{I18n, Paths};
    use crate::tui::wire::{echo_wire, finish};

    let d = TestDir::new("tui-undo-progress");
    d.dir("omarchy/default/i18n");
    d.file("omarchy/default/i18n/locales.json", include_str!("../i18n/fixtures/locales.json"));
    d.dir("catalog/de");
    d.file(
        "catalog/de/flea.json",
        r#"{
            "feedback.undo.again": "Rückgängig kann erneut versucht werden.",
            "trash.done.restored": {
                "one": "%2 von %1 Element wiederhergestellt",
                "other": "%2 von %1 Elementen wiederhergestellt"
            }
        }"#,
    );
    let mut m = frame_tests::model();
    m.i18n = I18n::load(Paths {
        omarchy: d.join("omarchy"),
        language_file: d.file("language", "de\n"),
        catalogs: vec![d.join("catalog"), crate::i18n::test_catalogs::english_only()],
    });
    assert_eq!(m.i18n.language(), "de");
    let (mut wire, reader) = echo_wire();
    for (suffix, expected) in [
        (r#","undo":{"retry":true,"completed":1,"total":2}"#, "1 von 2 Elementen wiederhergestellt · Rückgängig kann erneut versucht werden."),
        (r#","undo":{"retry":false,"completed":1,"total":2}"#, "1 von 2 Elementen wiederhergestellt"),
        ("", "x; restored 1 of 2 items; Undo can be tried again"),
    ] {
        let message = if suffix.is_empty() { expected } else { "already exists" };
        let line = format!(r#"{{"t":"error","where":"undo","path":"","msg":"{message}"{suffix}}}"#);
        m.receive(crate::jsondoc::parse(&line).unwrap(), &mut wire).unwrap();
        assert!(m.error.ends_with(expected), "{}", m.error);
        m.dismiss_error();
    }
    finish(wire, reader);
}
