//! SVG cuts for wheel actions and format categories, reusing context_menus::glyphs where shared.
use gpui::SharedString;

macro_rules! cut {
    ($d:literal) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" "#,
            r#"stroke-width="2" stroke-linecap="square" stroke-linejoin="miter"><path d=""#,
            $d,
            r#""/></svg>"#
        )
        .as_bytes()
    };
}

const MOVE_HORIZONTAL: (&str, &[u8]) = (
    "flea-wheel:move-horizontal",
    cut!("M4 12h16 M8 8l-4 4 4 4 M16 8l4 4-4 4"),
);
const MUSIC: (&str, &[u8]) = (
    "flea-wheel:music",
    cut!("M9 18V5l12-2v13 M3 15h6v6H3z M15 13h6v6h-6z"),
);
const FILM: (&str, &[u8]) = (
    "flea-wheel:film",
    cut!("M3 3h18v18H3z M7 3v18 M3 7.5h4 M3 12h18 M3 16.5h4 M17 3v18 M17 7.5h4 M17 16.5h4"),
);

pub fn mark(name: &str) -> (SharedString, &'static [u8]) {
    match name {
        "move-horizontal" => (
            SharedString::new_static(MOVE_HORIZONTAL.0),
            MOVE_HORIZONTAL.1,
        ),
        "music" => (SharedString::new_static(MUSIC.0), MUSIC.1),
        "film" => (SharedString::new_static(FILM.0), FILM.1),
        other => crate::g2::context_menus::glyphs::mark(other),
    }
}
