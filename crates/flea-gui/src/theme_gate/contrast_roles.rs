use super::contrast;
use crate::{g2::file_ops::palette::CardPalette, list::Palette, palette::Theme};
use gpui::{Hsla, TextStyle};

pub(super) fn check(
    label: &str,
    theme: Theme,
    list: &Palette,
    card: &CardPalette,
    mut floor: impl FnMut(&'static str, Hsla, Hsla, f64),
) -> Palette {
    // Theme.qml::sweep, same text and frame thresholds and both error/caption comparisons.
    for ground in [theme.background, theme.surface] {
        floor("foreground", theme.foreground, ground, 4.5);
        floor("muted", card.muted, ground, 4.5);
        floor("metadata", list.metadata, ground, 4.5);
        floor("metadata_glyph", list.metadata_frame, ground, 3.);
        floor(
            "footer_caption",
            crate::g2::status_feedback::Ink::interim(list).muted,
            ground,
            4.5,
        );
    }
    floor("muted_frame", list.muted_frame, theme.background, 3.);
    let footer = crate::g2::status_feedback::Ink::interim(list);
    floor(
        "footer_error",
        footer.error,
        theme.background,
        4.5_f64.max(contrast(footer.muted, theme.background)),
    );
    let status = crate::g2::status_feedback::Ink::on_surface(list);
    floor(
        "status_bar_error",
        status.error,
        theme.surface,
        4.5_f64.max(contrast(status.muted, theme.surface)),
    );
    floor("chrome_text", theme.foreground, theme.chrome(), 4.5);
    floor("chrome_glyph", list.metadata_frame, theme.chrome(), 3.);
    // Only LIGHT_SURFACE_FRAME, at 2.66 or above, waives this floor and rail_plus.
    floor("secondary_button", card.muted_frame, theme.surface, 3.);
    floor("accent_frame", card.accent_frame, theme.surface, 3.);
    floor("symlink", list.symlink, theme.background, 4.5);
    floor("executable", list.executable, theme.background, 4.5);
    floor(
        "error",
        card.error,
        theme.background,
        4.5_f64.max(contrast(card.muted, theme.background)),
    );
    floor(
        "status_error",
        card.error_on_surface,
        theme.surface,
        4.5_f64.max(contrast(card.muted, theme.surface)),
    );
    floor("copy_progress", card.accent_frame, card.surface, 3.);
    // The rail stands on the surface (Sidebar.qml, the HIG boards), so its text and edge floor there.
    let rail = crate::g2::rail_places::rows::rail_palette(&TextStyle::default(), theme);
    assert_eq!(rail.background, theme.surface, "{label}: rail ground");
    floor("rail_label", rail.foreground, rail.background, 4.5);
    floor("rail_caption", rail.metadata, rail.background, 4.5);
    floor("rail_cursor_edge", rail.accent_frame, rail.background, 3.);
    // palette.rs uses 3:1 for graphic ink; OMI-SPINNER.md prescribes the raw accent.
    floor("omi_accent", theme.accent, theme.background, 3.);
    floor("rail_plus", rail.muted_frame, rail.background, 3.);
    // The printer menu inherits the card surface and lifts the theme's own red on it (g2/print_convert/printer_menu.rs:232).
    let inherited = TextStyle {
        color: theme.foreground,
        background_color: Some(theme.surface),
        ..TextStyle::default()
    };
    let printer = Palette::inherited(&inherited, theme);
    floor("printer_menu_error", printer.error, theme.surface, 4.5);
    rail
}
