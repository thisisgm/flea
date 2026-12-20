//! The ink check fails on each board-state breach, so a refactor cannot make it vacuous.
use super::frame_gate::{assert_inks, theme, DISABLED_OPACITY};
use gpui::{Edges, Hsla, Quad, ScaledPixels};

// A control sits under frame_gate.rs's card thresholds and a card above them.
const CONTROL: (f32, f32) = (40., 20.);
const CARD: (f32, f32) = (300., 100.);

fn frame((width, height): (f32, f32), ink: Hsla) -> Quad {
    let mut quad = Quad {
        border_color: ink,
        border_widths: Edges::all(ScaledPixels(1.)),
        ..Quad::default()
    };
    quad.bounds.size.width = ScaledPixels(width);
    quad.bounds.size.height = ScaledPixels(height);
    quad
}

#[test]
fn vf_frames_inks_listed_surface_matches_its_census_row() {
    let theme = theme();
    let quads = [frame(CARD, theme.muted_frame)];
    assert_inks("chrome-focus-ring", &quads, 1., theme, 8.);
}

#[test]
#[should_panic(expected = "board-state frames differ")]
fn vf_frames_inks_borderless_surface_with_a_frame_fails() {
    let theme = theme();
    assert_inks(
        "chrome-focus-ring",
        &[frame(CONTROL, theme.foreground)],
        1.,
        theme,
        8.,
    );
}

#[test]
#[should_panic(expected = "board-state frames differ")]
fn vf_frames_inks_unlisted_surface_in_a_board_state_fails() {
    let theme = theme();
    assert_inks(
        "unlisted",
        &[frame(CONTROL, theme.accent_frame)],
        1.,
        theme,
        8.,
    );
}

#[test]
#[should_panic(expected = "neither full nor disabled")]
fn vf_frames_inks_other_opacity_fails() {
    let theme = theme();
    let mut ink = theme.muted_frame;
    ink.a = 0.3;
    assert_inks("unlisted", &[frame(CONTROL, ink)], 1., theme, 8.);
}

#[test]
#[should_panic(expected = "has no HIG role")]
fn vf_frames_inks_disabled_accent_fails() {
    let theme = theme();
    let ink = Hsla {
        a: DISABLED_OPACITY,
        ..theme.accent_frame
    };
    assert_inks("unlisted", &[frame(CONTROL, ink)], 1., theme, 8.);
}

#[test]
#[should_panic(expected = "card frame must use muted_frame")]
fn vf_frames_inks_card_in_foreground_fails() {
    let theme = theme();
    assert_inks("unlisted", &[frame(CARD, theme.foreground)], 1., theme, 8.);
}

fn focused_primary(theme: crate::palette::Theme) -> [Quad; 2] {
    let colors = crate::controls::Colors::for_theme(theme, theme.background, theme.foreground);
    let mut ring = frame(CONTROL, colors.on_accent);
    ring.corner_radii = gpui::Corners::all(ScaledPixels(5.));
    ring.border_widths = Edges::all(ScaledPixels(2.));
    ring.background = gpui::transparent_black().into();
    let mut fill = ring;
    fill.background = colors.focus.into();
    fill.border_widths = Edges::all(ScaledPixels(0.));
    [fill, ring]
}

#[test]
#[should_panic(expected = "has no HIG role")]
fn vf_frames_inks_button_ring_ink_requires_the_button_fill() {
    let theme = theme();
    let [_, ring] = focused_primary(theme);
    assert_inks("unlisted", &[ring], 1., theme, 8.);
}

#[test]
#[should_panic(expected = "must be 2 px on every side")]
fn vf_frames_inks_button_ring_rejects_a_missing_edge() {
    let theme = theme();
    let [fill, mut ring] = focused_primary(theme);
    ring.border_widths.left = ScaledPixels(0.);
    assert_inks("unlisted", &[fill, ring], 1., theme, 8.);
}

#[test]
#[should_panic(expected = "must follow the button corner radius")]
fn vf_frames_inks_button_ring_rejects_an_asymmetric_corner() {
    let theme = theme();
    let [fill, mut ring] = focused_primary(theme);
    ring.corner_radii.top_left = ScaledPixels(0.);
    assert_inks("unlisted", &[fill, ring], 1., theme, 8.);
}
