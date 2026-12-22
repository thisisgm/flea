//! The ink check fails on each board-state breach, so a refactor cannot make it vacuous.
use super::frame_gate::{assert_inks, theme};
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
#[should_panic(expected = "frame opacity must be opaque")]
fn vf_frames_inks_other_opacity_fails() {
    let theme = theme();
    let mut ink = theme.muted_frame;
    ink.a = 0.3;
    assert_inks("unlisted", &[frame(CONTROL, ink)], 1., theme, 8.);
}

#[test]
#[should_panic(expected = "frame opacity must be opaque")]
fn vf_frames_inks_disabled_accent_fails() {
    let theme = theme();
    let ink = theme.accent_frame.opacity(0.55);
    assert_inks("unlisted", &[frame(CONTROL, ink)], 1., theme, 8.);
}

#[test]
#[should_panic(expected = "card frame must use muted_frame")]
fn vf_frames_inks_card_in_foreground_fails() {
    let theme = theme();
    assert_inks("unlisted", &[frame(CARD, theme.foreground)], 1., theme, 8.);
}

fn button_frames(primary: bool, destructive: bool, inset: Option<f32>) {
    let theme = theme();
    let colors = crate::controls::Colors::for_theme(theme, theme.background, theme.foreground);
    let paint = crate::controls::button_paint(
        colors,
        flea::ui_logic_file_ops::card::ButtonState {
            primary,
            destructive,
            focused: true,
            ..Default::default()
        },
    );
    let mut fill = frame(CONTROL, gpui::transparent_black());
    fill.background = paint.ground.into();
    fill.border_widths = Edges::default();
    let bounds = fill.bounds;
    let mut quads = vec![fill];
    if let Some(inset) = inset {
        let mut ring = frame(CONTROL, colors.focus);
        ring.bounds = bounds.inset(ScaledPixels(inset));
        quads.push(ring);
    }
    super::frame_gate::assert_button("filled", &quads, bounds, 1., 0., &paint);
}

#[test]
fn vf_frames_inks_focused_fills_need_no_border() {
    for (primary, destructive) in [(false, false), (true, false), (false, true)] {
        button_frames(primary, destructive, None);
    }
}

#[test]
#[should_panic(expected = "button has a ring or colored focus border")]
fn vf_frames_inks_primary_rejects_an_inner_ring() {
    button_frames(true, false, Some(2.));
}

#[test]
#[should_panic(expected = "button has a ring or colored focus border")]
fn vf_frames_inks_primary_rejects_an_exterior_ring() {
    button_frames(true, false, Some(-4.));
}

#[test]
#[should_panic(expected = "button has a ring or colored focus border")]
fn vf_frames_inks_destructive_rejects_an_inner_ring() {
    button_frames(false, true, Some(2.));
}

#[test]
#[should_panic(expected = "button has a ring or colored focus border")]
fn vf_frames_inks_destructive_rejects_an_exterior_ring() {
    button_frames(false, true, Some(-4.));
}

#[test]
#[should_panic(expected = "button has a ring or colored focus border")]
fn vf_frames_inks_secondary_rejects_a_flush_focus_border() {
    button_frames(false, false, Some(0.));
}

#[test]
#[should_panic(expected = "button has a ring or colored focus border")]
fn vf_frames_inks_secondary_rejects_an_inner_ring() {
    button_frames(false, false, Some(2.));
}

#[test]
#[should_panic(expected = "button has a ring or colored focus border")]
fn vf_frames_inks_secondary_rejects_an_exterior_ring() {
    button_frames(false, false, Some(-4.));
}
