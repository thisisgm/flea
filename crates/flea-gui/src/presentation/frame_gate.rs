//! Test-only checks of the quads submitted by real mounted surfaces.
use crate::{controls, palette::Theme};
use gpui::{Bounds, Corners, Edges, Pixels, Quad, ScaledPixels, VisualTestContext};

// A frame taller and wider than any control is a card, and a card has no exception state.
const CARD_MIN_HEIGHT: f32 = 80.;
const CARD_MIN_WIDTH: f32 = 200.;
// The boards draw a disabled control's frame at this opacity.
pub(crate) const DISABLED_OPACITY: f32 = 0.55;

/// Frames one paint draws in a board state; every other frame is muted_frame at full opacity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct States {
    pub foreground: usize,
    pub accent_frame: usize,
    pub error_on_surface: usize,
    pub disabled_foreground: usize,
    pub disabled_muted: usize,
}

pub(crate) const NONE: States = States {
    foreground: 0,
    accent_frame: 0,
    error_on_surface: 0,
    disabled_foreground: 0,
    disabled_muted: 0,
};

pub(crate) fn theme() -> Theme {
    let theme = Theme::from_text(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/sunset/colors.toml"
    )));
    assert_ne!(
        theme.muted_frame, theme.metadata_frame,
        "fixture must distinguish frame roles"
    );
    theme
}

pub(crate) fn capture(cx: &mut VisualTestContext) -> (f32, Vec<Quad>) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        (window.scale_factor(), window.painted_quads())
    })
}

pub(crate) fn assert_frame(
    name: &str,
    cx: &mut VisualTestContext,
    bounds: Bounds<Pixels>,
    radius: f32,
    theme: Theme,
) {
    let (scale, quads) = capture(cx);
    let own: Vec<_> = quads
        .iter()
        .filter(|quad| quad.bounds == bounds.scale(scale) && quad.border_widths.top.0 > 0.)
        .collect();
    assert!(
        !own.is_empty(),
        "{name}: mounted surface painted no frame at {bounds:?}"
    );
    // CSS and GPUI clamp a circular corner to half the shorter edge.
    let painted_radius = radius
        .min(f32::from(bounds.size.width) / 2.)
        .min(f32::from(bounds.size.height) / 2.);
    let mut failures = Vec::new();
    for quad in own {
        let radii = quad.corner_radii;
        for got in [
            radii.top_left,
            radii.top_right,
            radii.bottom_left,
            radii.bottom_right,
        ] {
            if got.0 / scale != painted_radius {
                failures.push(format!(
                    "radius={} expected={painted_radius}",
                    got.0 / scale
                ));
            }
        }
        if quad.border_color != theme.muted_frame {
            failures.push(format!(
                "ink={:?} expected=muted_frame({:?})",
                quad.border_color, theme.muted_frame
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{name}: painted frame violations: {failures:?}"
    );
    println!("VF_FRAMES surface={name} radius={radius} ink=muted_frame PASS");
}

pub(crate) fn assert_unframed(
    name: &str,
    cx: &mut VisualTestContext,
    bounds: Bounds<Pixels>,
    board: &str,
) {
    let (scale, quads) = capture(cx);
    assert!(
        quads.iter().any(|q| q.bounds == bounds.scale(scale)),
        "{name}: bare surface must paint"
    );
    assert!(
        !quads.iter().any(|q| q.bounds == bounds.scale(scale)
            && q.border_color.a > 0.
            && q.border_widths.top.0 > 0.),
        "{name}: {board} draws no outer frame"
    );
    println!("VF_FRAMES surface={name} unframed={board} PASS");
}

// Filled buttons paint either one bordered quad or a fill and a focus overlay at the same bounds.
pub(crate) fn assert_filled_button_ring(
    name: &str,
    quad: &Quad,
    quads: &[Quad],
    scale: f32,
    corner: f32,
    theme: Theme,
) -> bool {
    let no_border = Edges::all(ScaledPixels(0.));
    let width = quad.bounds.size.width.0 / scale;
    let height = quad.bounds.size.height.0 / scale;
    if quad.border_widths == no_border
        || quad.border_color.a == 0.
        || width >= CARD_MIN_WIDTH
        || height >= CARD_MIN_HEIGHT
    {
        return false;
    }
    let has_fill = |ground| {
        if quad.background.is_transparent() {
            quads.iter().any(|fill| {
                fill.bounds == quad.bounds
                    && fill.border_widths == no_border
                    && fill.background.as_solid() == Some(ground)
            })
        } else {
            quad.background.as_solid() == Some(ground)
        }
    };
    let is_ring = [theme.background, theme.surface].into_iter().any(|ground| {
        let colors = controls::Colors::for_theme(theme, ground, theme.foreground);
        (quad.border_color == colors.on_accent && colors.primary.into_iter().any(has_fill))
            || (quad.border_color == colors.urgent_label
                && [0.20, 0.24, 0.28]
                    .into_iter()
                    .any(|alpha| has_fill(colors.urgent.opacity(alpha))))
    });
    if is_ring {
        assert_eq!(
            quad.border_widths,
            Edges::all(ScaledPixels(2. * scale)),
            "{name}: filled button focus ring must be 2 px on every side"
        );
        let radius = ScaledPixels(controls::radius(corner, 5.) * scale);
        assert_eq!(
            quad.corner_radii,
            Corners::all(radius),
            "{name}: filled button focus ring must follow the button corner radius"
        );
    }
    is_ring
}

#[test]
fn solid_filled_button_rings_require_matching_button_paint_and_geometry() {
    use gpui::{point, size, BorderStyle};

    let theme = theme();
    let colors = controls::Colors::for_theme(theme, theme.surface, theme.foreground);
    for corner in [0., 8.] {
        let radius = if corner == 0. { 0. } else { 5. };
        let ring = Quad {
            bounds: Bounds::new(
                point(ScaledPixels(0.), ScaledPixels(0.)),
                size(ScaledPixels(90.), ScaledPixels(30.)),
            ),
            background: colors.primary[0].into(),
            border_color: colors.on_accent,
            border_widths: Edges::all(ScaledPixels(2.)),
            corner_radii: Corners::all(ScaledPixels(radius)),
            border_style: BorderStyle::Solid,
            ..Quad::default()
        };
        let check =
            |quad: &Quad| assert_filled_button_ring("solid ring", quad, &[], 1., corner, theme);
        assert!(check(&ring));

        let mut wrong = ring;
        wrong.background = theme.surface.into();
        assert!(!check(&wrong));
        wrong = ring;
        wrong.border_color = theme.accent_frame;
        assert!(!check(&wrong));
        wrong = ring;
        wrong.bounds.size = size(ScaledPixels(300.), ScaledPixels(240.));
        assert!(!check(&wrong));
        wrong = ring;
        wrong.border_widths.bottom = ScaledPixels(1.);
        assert!(std::panic::catch_unwind(|| check(&wrong)).is_err());
        wrong = ring;
        wrong.corner_radii.bottom_left = ScaledPixels(radius + 1.);
        assert!(std::panic::catch_unwind(|| check(&wrong)).is_err());
    }
}

pub(crate) fn assert_inks(name: &str, quads: &[Quad], scale: f32, theme: Theme, corner: f32) {
    let roles = [
        theme.muted_frame,
        theme.foreground,
        theme.accent_frame,
        theme.error_on_surface,
        theme.metadata_frame,
    ];
    assert!(
        roles
            .iter()
            .enumerate()
            .all(|(i, a)| roles[i + 1..].iter().all(|b| a != b)),
        "{name}: the theme must keep every frame role distinct"
    );
    let focused_control = name.starts_with("settings-").then(|| {
        crate::g2::settings_pages::seams::Ink::inherited(&gpui::TextStyle::default(), theme)
            .focused_row()
            .muted_frame
    });
    let checkbox_inks = [theme.background, theme.surface]
        .map(|ground| crate::controls::Colors::for_theme(theme, ground, theme.foreground).off);
    let mut states = NONE;
    let mut count = 0;
    for quad in quads {
        if assert_filled_button_ring(name, quad, quads, scale, corner, theme) {
            count += 1;
            continue;
        }
        let widths = quad.border_widths;
        if ![widths.top, widths.right, widths.bottom, widths.left]
            .iter()
            .all(|w| w.0 > 0.)
            || quad.border_color.a == 0.
        {
            continue;
        }
        let disabled = quad.border_color.a == DISABLED_OPACITY;
        let width = quad.bounds.size.width.0 / scale;
        let height = quad.bounds.size.height.0 / scale;
        if [theme.background, theme.surface].iter().any(|&ground| {
            let colors = crate::controls::Colors::for_theme(theme, ground, theme.foreground);
            [colors.bezel, colors.focus].into_iter().any(|ink| {
                quad.border_color == ink.opacity(if disabled { DISABLED_OPACITY } else { 1. })
            })
        }) {
            assert_eq!(widths.top.0, scale);
            assert!(
                height < CARD_MIN_HEIGHT || name == "bulk-rename",
                "{name}: unexpected tall field bezel"
            );
            count += 1;
            continue;
        }
        if checkbox_inks.iter().any(|ink| {
            quad.border_color == ink.opacity(if disabled { DISABLED_OPACITY } else { 1. })
        }) && (width - height).abs() < 0.5
            && widths.top.0 / scale >= 1.5
        {
            count += 1;
            continue;
        }
        assert!(
            disabled || quad.border_color.a == 1.,
            "{name}: frame opacity {} is neither full nor disabled",
            quad.border_color.a
        );
        let mut ink = quad.border_color;
        ink.a = 1.;
        if height > CARD_MIN_HEIGHT && width > CARD_MIN_WIDTH {
            assert_eq!(
                quad.border_color, theme.muted_frame,
                "{name}: card frame must use muted_frame"
            );
        }
        let slot = if (ink == theme.muted_frame || Some(ink) == focused_control) && !disabled {
            None
        } else if ink == theme.muted_frame {
            Some(&mut states.disabled_muted)
        } else if ink == theme.foreground && disabled {
            Some(&mut states.disabled_foreground)
        } else if ink == theme.foreground {
            Some(&mut states.foreground)
        } else if ink == theme.accent_frame && !disabled {
            Some(&mut states.accent_frame)
        } else if ink == theme.error_on_surface && !disabled {
            Some(&mut states.error_on_surface)
        } else {
            panic!("{name}: frame ink {:?} has no HIG role", quad.border_color)
        };
        if let Some(slot) = slot {
            *slot += 1;
        }
        count += 1;
    }
    assert!(count > 0, "{name}: no painted frame receipt");
    let expected = super::frame_census::CENSUS
        .iter()
        .find(|(surface, _)| *surface == name)
        .map_or(NONE, |(_, states)| *states);
    assert_eq!(
        states, expected,
        "{name}: board-state frames differ from presentation/frame_census.rs"
    );
}

#[derive(Default)]
pub(crate) struct Marks(pub std::cell::RefCell<Vec<(String, gpui::Hsla, bool)>>);
impl gpui::Global for Marks {}

pub(crate) fn mark(id: &str, color: gpui::Hsla, lifted: bool, cx: &gpui::App) {
    if let Some(receipts) = cx.try_global::<Marks>() {
        receipts.0.borrow_mut().push((id.into(), color, lifted));
    }
}
