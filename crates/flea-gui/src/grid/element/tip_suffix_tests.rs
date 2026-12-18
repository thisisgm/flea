use super::{hovered_tile, prepare, run, with_window, wrap, Metrics};
use crate::row::filename::tests::glyph_x;
use gpui::px;

#[test]
fn issue_719_grid_tip_wraps_a_bare_extension_when_the_token_is_too_wide() {
    with_window(|window| {
        let mut metrics = Metrics::board();
        let font = gpui::font("JetBrains Mono");
        let size = px(metrics.caption);
        let width = f32::from(run("a", &font, size, window).line().width) * 7.25;
        metrics.min_cell = width / 2. + metrics.gap;
        let extension = ".jpeg";
        let name = (12..19)
            .map(|digits| format!("\u{5d0} IMG{}{extension}", "2".repeat(digits)))
            .find(|name| {
                let dot = name.len() - extension.len();
                wrap(name, &font, size, width, window)
                    .iter()
                    .any(|line| line.end > dot && line.end < name.len())
            })
            .expect("the unadjusted wrap splits the extension");
        let tip = prepare(
            None,
            &hovered_tile(),
            &name,
            &metrics,
            (340., 500.),
            &font,
            window,
        );
        let last = tip.lines.last().unwrap().line();
        let start = "\u{200f}\u{2066}".len();
        let end = start + extension.len();
        assert_eq!(last.len, end + '\u{2069}'.len_utf8());
        assert!((start..end - 1).all(|at| glyph_x(last, at) < glyph_x(last, at + 1)));
    });
}

#[test]
fn issue_719_grid_tip_isolates_the_wrapped_year_with_its_extension() {
    with_window(|window| {
        let mut metrics = Metrics::board();
        let font = gpui::font("JetBrains Mono");
        let size = px(metrics.caption);
        let width = f32::from(run("a", &font, size, window).line().width) * 14.25;
        metrics.min_cell = width / 2. + metrics.gap;
        let name = "\u{5d0} My Movie 2026.mkv";
        let fragment = "2026.mkv";
        assert!(run("My Movie 2026.mkv", &font, size, window).line().width > px(width));
        let ranges = wrap(name, &font, size, width, window);
        assert_eq!(ranges.len(), 2);
        assert_eq!(&name[ranges[1].clone()], fragment);
        let tip = prepare(
            None,
            &hovered_tile(),
            name,
            &metrics,
            (340., 500.),
            &font,
            window,
        );
        assert_eq!(tip.lines.len(), 2);
        let last = tip.lines[1].line();
        let start = "\u{200f}\u{2066}".len();
        let end = start + fragment.len();
        assert_eq!(last.len, end + '\u{2069}'.len_utf8());
        assert!((start..end - 1).all(|at| glyph_x(last, at) < glyph_x(last, at + 1)));
    });
}
