//! The window buttons' marks: one box and one stroke for all six at each size.
use super::{MARK, OMARCHY_MARK};

macro_rules! filled {
    ($key:literal, $side:literal, $path:literal) => {
        Some((
            concat!("flea-chrome:window-", $key, "-", $side).into(),
            concat!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 "#,
                $side,
                " ",
                $side,
                r#"" fill="currentColor"><path fill-rule="evenodd" d=""#,
                $path,
                r#""/></svg>"#
            )
            .as_bytes(),
        ))
    };
}

macro_rules! drawn {
    ($key:literal, $side:literal, $stroke:literal, $path:literal) => {
        Some((
            concat!("flea-chrome:window-", $key, "-", $side).into(),
            concat!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 "#,
                $side,
                " ",
                $side,
                r#"" fill="none" stroke="currentColor" stroke-width=""#,
                $stroke,
                r#"" stroke-linecap="square" stroke-linejoin="miter"><path d=""#,
                $path,
                r#""/></svg>"#
            )
            .as_bytes(),
        ))
    };
}

/// Each mark fills the same square: 3 to 13 of 16, 2 to 12 of 14 and 4 to 20 of 24.
/// The two fixed sizes land on whole device pixels at scale 2; any other size scales the 24-unit drawing.
#[rustfmt::skip]
pub(super) fn svg(name: &str, side: f32) -> Option<(gpui::SharedString, &'static [u8])> {
    let name = name.strip_prefix("window-")?;
    if side == MARK {
        return match name {
            "minimize" => filled!("minimize", "16", "M3 11.5h10V13H3z"),
            "maximize" => filled!("maximize", "16", "M3 3h10v10H3zM4.5 4.5v7h7v-7z"),
            "restore" => filled!("restore", "16", "M3 6h7v7H3zM4.5 7.5v4h4v-4zM6 3h7v7h-1.5V4.5H6z"),
            "fullscreen" => filled!("fullscreen", "16", "M3 3h3.5v1.5h-2v2H3zM9.5 3H13v3.5h-1.5v-2h-2zM3 9.5h1.5v2h2V13H3zM11.5 9.5H13V13H9.5v-1.5h2z"),
            "unfullscreen" => filled!("unfullscreen", "16", "M5 3h1.5v3.5H3V5h2zM9.5 3H11v2h2v1.5H9.5zM3 9.5h3.5V13H5v-2H3zM9.5 9.5H13V11h-2v2H9.5z"),
            "close" => drawn!("close", "16", "1.5", "M4.06 4.06l7.88 7.88M11.94 4.06L4.06 11.94"),
            _ => None,
        };
    }
    if side == OMARCHY_MARK {
        return match name {
            "minimize" => filled!("minimize", "14", "M2 11h10v1H2z"),
            "maximize" => filled!("maximize", "14", "M2 2h10v10H2zM3 3v8h8V3z"),
            "restore" => filled!("restore", "14", "M2 5h7v7H2zM3 6v5h5V6zM5 2h7v7h-1V3H5z"),
            "fullscreen" => filled!("fullscreen", "14", "M2 2h3.5v1H3v2.5H2zM8.5 2H12v3.5h-1V3H8.5zM2 8.5h1V11h2.5v1H2zM11 8.5h1V12H8.5v-1H11z"),
            "unfullscreen" => filled!("unfullscreen", "14", "M4.5 2h1v3.5H2v-1h2.5zM8.5 2h1v2.5H12v1H8.5zM2 8.5h3.5V12h-1V9.5H2zM8.5 8.5H12v1H9.5V12h-1z"),
            "close" => drawn!("close", "14", "1", "M2.7 2.7l8.6 8.6M11.3 2.7L2.7 11.3"),
            _ => None,
        };
    }
    match name {
        "minimize" => drawn!("minimize", "24", "2", "M5 19h14"),
        "maximize" => drawn!("maximize", "24", "2", "M5 5h14v14H5z"),
        "restore" => drawn!("restore", "24", "2", "M5 9h10v10H5z M9 5h10v10"),
        "fullscreen" => drawn!("fullscreen", "24", "2", "M5 9V5h4 M15 5h4v4 M19 15v4h-4 M9 19H5v-4"),
        "unfullscreen" => drawn!("unfullscreen", "24", "2", "M9 5v4H5 M19 9h-4V5 M15 19v-4h4 M5 15h4v4"),
        "close" => drawn!("close", "24", "2", "M5.4 5.4l13.2 13.2M18.6 5.4L5.4 18.6"),
        _ => None,
    }
}
