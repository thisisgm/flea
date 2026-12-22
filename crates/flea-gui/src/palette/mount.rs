//! The two inks a drive's mount square is filled with.
use super::{color, on_ground, role, Theme};
use flea::theme::{ratio, Color};
use gpui::Hsla;

/// The contrast a drive square is fitted to, above the 3:1 it must show: Omarchy draws the focused window at 98.5% opacity.
const MOUNT_CONTRAST: f64 = 3.1;
/// The luminance step that tells the two states apart without hue.
const MOUNT_STEP: f64 = 1.5;
/// The least green over its weakest channel that still reads as green on a small square.
const MOUNT_CHROMA: f64 = 0.15;

type MountInks = Option<([Hsla; 5], [Hsla; 2])>;
thread_local! {
    static MOUNT: std::cell::Cell<MountInks> = const { std::cell::Cell::new(None) };
}
#[cfg(test)]
thread_local! {
    pub(crate) static MOUNT_FITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The drive-square inks both sidebars share: the theme's green and a neutral grey, fitted once per theme.
pub(crate) fn mount_inks(theme: &Theme) -> [Hsla; 2] {
    let key = [
        theme.background,
        theme.surface,
        theme.foreground,
        theme.accent,
        theme.executable,
    ];
    if let Some((cached, inks)) = MOUNT.get()
        && cached == key
    {
        return inks;
    }
    let inks = fit(theme);
    MOUNT.set(Some((key, inks)));
    inks
}

fn fit(theme: &Theme) -> [Hsla; 2] {
    #[cfg(test)]
    MOUNT_FITS.set(MOUNT_FITS.get() + 1);
    // Every row a square sits on: at rest, the current place, and the keyboard's row in the main and picker sidebars.
    let washes = [
        (theme.foreground, crate::controls::ROW_FOCUS),
        (theme.foreground, crate::controls::CURSOR),
        (theme.accent, crate::controls::CURSOR),
    ]
    .map(|(ink, strength)| color(ink).alpha(strength.into()));
    let grounds = [theme.background, theme.surface]
        .map(color)
        .into_iter()
        .flat_map(|ground| {
            let [place, cursor, accent] = washes.map(|wash| wash.over(ground).quantized());
            [ground, place, cursor, accent]
        });
    // The quietest grey that clears the floor, so a mounted square always outweighs it.
    let light = color(theme.background).luminance() > 0.179;
    let extreme = if light { Color::WHITE } else { Color::BLACK };
    let grey = grounds.clone().fold(role(extreme), |ink, ground| {
        on_ground(ink, ground, MOUNT_CONTRAST)
    });
    let fitted = |ink| {
        grounds.clone().fold(ink, |ink, ground| {
            on_ground(ink, ground, MOUNT_STEP * ratio(color(grey), ground))
        })
    };
    let own = fitted(theme.executable);
    let Color { r, g, b, .. } = color(own);
    // Vantablack and Matte Black set green to another colour, and some greens lose their hue once they clear the floor.
    let green = if g > r && g > b && g - r.min(b) >= MOUNT_CHROMA {
        own
    } else {
        let [r, g, b] = if light {
            [64., 160., 43.]
        } else {
            [158., 206., 106.]
        };
        fitted(role(Color::rgb(r / 255., g / 255., b / 255.)))
    };
    [green, grey]
}
