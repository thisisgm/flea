//! Cached contrast recipes for the independent chrome and listing producers.
use super::{HIDDEN_NAME_SLOT, INK_COUNT, MARKED_WASH, TEXT_CONTRAST};
use crate::{
    list,
    palette::{self, Theme},
};
use flea::theme::{Color, Material, ThemeColors};
use gpui::{Hsla, Rgba};

// Non-text frames and row clip marks need 3.5:1 contrast over row washes.
const FRAME_CONTRAST: f64 = 3.55;
const NAME_REST_CONTRAST: f64 = 5.55;
const DROP_CAPTION: usize = HIDDEN_NAME_SLOT + 1;
const CODE_INKS: std::ops::Range<usize> = DROP_CAPTION + 1..GUTTER;
const GUTTER: usize = INK_COUNT - 1;

pub(super) fn role(color: Color) -> Hsla {
    Rgba {
        r: color.r as f32,
        g: color.g as f32,
        b: color.b as f32,
        a: color.a as f32,
    }
    .into()
}

pub(super) fn row_washes(colors: &ThemeColors) -> [Color; 3] {
    [
        colors.accent.alpha(f64::from(list::CURSOR_WASH)),
        colors.foreground.alpha(f64::from(list::GREY_CURSOR)),
        colors.foreground.alpha(f64::from(MARKED_WASH)),
    ]
}

pub(super) fn inks(
    colors: &ThemeColors,
    alpha: u8,
    washes: &[Color],
    theme: Theme,
) -> [Hsla; INK_COUNT] {
    let material = Material::from_colors(colors, true);
    let (foreground, muted, metadata) = material.inks_over_washes(alpha, TEXT_CONTRAST, washes);
    let lift = |ink| material.lift_over_washes(ink, alpha, TEXT_CONTRAST, washes);
    let lift_frame = |ink| material.lift_over_washes(ink, alpha, FRAME_CONTRAST, washes);
    // Link and program names rest on the bare plane, so there they read at least as strongly as a caption.
    let lift_name = |ink| material.lift_ink(lift(ink), alpha, NAME_REST_CONTRAST, Some(muted));
    let bright = material.lift_ink(
        colors.opaqueForegroundBright,
        alpha,
        TEXT_CONTRAST,
        Some(foreground),
    );
    let hidden = material.lift_over_washes(
        muted
            .alpha(palette::HIDDEN_NAME_STRENGTH)
            .over(colors.background)
            .quantized(),
        alpha,
        palette::NAME_CONTRAST,
        &[],
    );
    // Accent fills keep the original palette; a separate ink lifts drop captions.
    let chrome: [_; HIDDEN_NAME_SLOT] = [
        foreground,
        bright,
        muted,
        metadata,
        lift_frame(colors.opaqueMetadataFrame),
        lift_frame(colors.opaqueMutedFrame),
        colors.accent,
        colors.accentFrame,
        lift_name(colors.opaqueSymlink),
        lift_name(colors.opaqueExecutable),
        lift(colors.opaqueError),
        lift(colors.opaqueErrorOnSurface),
    ]
    .map(role);
    let mut inks = [role(hidden); INK_COUNT];
    inks[..HIDDEN_NAME_SLOT].copy_from_slice(&chrome);
    inks[DROP_CAPTION] = role(lift(colors.accent));
    inks[CODE_INKS].copy_from_slice(&theme.code_inks.map(|ink| {
        role(material.lift_over_washes(palette::color(ink), alpha, TEXT_CONTRAST, &[]))
    }));
    inks[GUTTER] =
        role(material.lift_over_washes(palette::color(theme.gutter), alpha, TEXT_CONTRAST, &[]));
    inks
}

pub(super) fn apply(theme: &mut Theme, colors: [Hsla; INK_COUNT]) {
    [
        theme.foreground,
        theme.foreground_bright,
        theme.muted,
        theme.metadata,
        theme.metadata_frame,
        theme.muted_frame,
        _,
        _,
        theme.symlink,
        theme.executable,
        theme.error,
        theme.error_on_surface,
        ..,
    ] = colors;
}

pub(super) fn apply_document(theme: &mut Theme, inks: [Hsla; INK_COUNT]) {
    theme.code_inks.copy_from_slice(&inks[CODE_INKS]);
    theme.gutter = inks[GUTTER];
}

#[derive(Clone, Copy)]
pub(crate) struct RowMarks {
    pub active: Hsla,
    pub metadata_frame: Hsla,
    pub muted_frame: Hsla,
}

pub(super) fn row_marks(inks: [Hsla; INK_COUNT]) -> RowMarks {
    // Active marks use the secondary text rung so the file name stays brighter.
    RowMarks {
        active: inks[2],
        // A saturated metadata frame can land on the primary ink, as in White.
        metadata_frame: if inks[4] == inks[0] { inks[5] } else { inks[4] },
        muted_frame: inks[5],
    }
}

pub(super) fn drop_caption(inks: [Hsla; INK_COUNT]) -> Hsla {
    inks[DROP_CAPTION]
}

pub(super) fn lookup(theme: &Theme, inks: [Hsla; INK_COUNT], color: Hsla) -> Hsla {
    [
        (theme.foreground, inks[0]),
        (theme.foreground_bright, inks[1]),
        (theme.muted, inks[2]),
        (theme.metadata, inks[3]),
        (theme.metadata_frame, inks[4]),
        (theme.muted_frame, inks[5]),
        (theme.accent, inks[6]),
        (theme.accent_frame, inks[7]),
        (theme.symlink, inks[8]),
        (theme.executable, inks[9]),
        (theme.error, inks[10]),
        (theme.error_on_surface, inks[11]),
    ]
    .into_iter()
    .find_map(|(original, lifted)| (original == color).then_some(lifted))
    .unwrap_or(color)
}
