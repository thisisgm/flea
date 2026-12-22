//! Test-only checks of the quads submitted by real mounted surfaces.
use crate::{controls, palette::Theme};
use gpui::{Bounds, Corners, Edges, Pixels, Quad, ScaledPixels, VisualTestContext};

// A frame taller and wider than any control is a card, and a card has no exception state.
const CARD_MIN_HEIGHT: f32 = 80.;
const CARD_MIN_WIDTH: f32 = 200.;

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

pub(crate) fn button_borders(
    bounds: Bounds<ScaledPixels>,
    quads: &[Quad],
    scale: f32,
) -> impl Iterator<Item = &Quad> {
    quads.iter().filter(move |quad| {
        let inset = quad.bounds.left() - bounds.left();
        quad.border_color.a > 0.
            && quad.border_widths != Edges::default()
            && inset.0.abs() <= 8. * scale
            && bounds.inset(inset) == quad.bounds
    })
}

pub(crate) fn assert_button(
    name: &str,
    quads: &[Quad],
    bounds: Bounds<ScaledPixels>,
    scale: f32,
    corner: f32,
    paint: &controls::ButtonPaint,
) {
    let radii = Corners::all(ScaledPixels(
        controls::control_radius(corner, controls::Radius::Standard) * scale,
    ));
    assert!(
        quads.iter().any(|quad| quad.bounds == bounds
            && quad.background.as_solid() == Some(paint.ground)
            && quad.corner_radii == radii),
        "{name}: button fill and corners must match its bounds"
    );
    let borders: Vec<_> = button_borders(bounds, quads, scale).collect();
    if let Some((ink, width, _, outset)) = paint.frame(corner) {
        assert_eq!(outset, 0.);
        assert_eq!(
            width, 1.,
            "{name}: only the resting neutral bezel is allowed"
        );
        assert_eq!(borders.len(), 1, "{name}: expected one flush button border");
        let [border] = borders.as_slice() else {
            unreachable!()
        };
        assert_eq!(border.bounds, bounds, "{name}: button border must be flush");
        assert_eq!(border.border_color, ink);
        assert_eq!(
            border.border_widths,
            Edges::all(ScaledPixels(width * scale))
        );
        assert_eq!(border.corner_radii, radii);
    } else {
        assert!(
            borders.is_empty(),
            "{name}: button has a ring or colored focus border"
        );
    }
}

pub(crate) fn assert_inks(name: &str, quads: &[Quad], scale: f32, theme: Theme, _corner: f32) {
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
    let controls = [theme.background, theme.surface]
        .map(|ground| controls::Colors::for_theme(theme, ground, theme.foreground));
    let checkbox_inks =
        controls.map(|colors| [colors.off, crate::controls::checkbox_border(colors, false)]);
    for quad in quads {
        let fill = quad.background.as_solid();
        let height = quad.bounds.size.height.0 / scale;
        if (controls::HIT_MIN..CARD_MIN_HEIGHT).contains(&height)
            && controls.iter().any(|c| {
                c.primary
                    .into_iter()
                    .chain(c.urgent_solid)
                    .chain(c.primary_tint)
                    .chain(c.urgent_tint)
                    .any(|ink| fill == Some(ink))
            })
        {
            assert!(
                button_borders(quad.bounds, quads, scale).next().is_none(),
                "{name}: button has a ring or colored focus border"
            );
        }
    }
    let mut states = NONE;
    let mut count = 0;
    for quad in quads {
        let widths = quad.border_widths;
        if ![widths.top, widths.right, widths.bottom, widths.left]
            .iter()
            .all(|w| w.0 > 0.)
            || quad.border_color.a == 0.
        {
            continue;
        }
        assert_eq!(
            quad.border_color.a, 1.,
            "{name}: frame opacity must be opaque"
        );
        let disabled = controls
            .iter()
            .any(|colors| colors.disabled_ink == quad.border_color);
        let width = quad.bounds.size.width.0 / scale;
        let height = quad.bounds.size.height.0 / scale;
        if controls
            .iter()
            .any(|colors| [colors.bezel, colors.focus, colors.urgent].contains(&quad.border_color))
        {
            let focused = controls
                .iter()
                .any(|colors| quad.border_color == colors.focus);
            assert!(
                widths == Edges::all(ScaledPixels(scale))
                    || (focused && widths == Edges::all(ScaledPixels(2. * scale))),
                "{name}: shared bezels and focus outlines must have uniform edges"
            );
            assert!(
                height < CARD_MIN_HEIGHT || name == "bulk-rename",
                "{name}: unexpected tall field bezel"
            );
            count += 1;
            continue;
        }
        if (disabled
            || checkbox_inks
                .iter()
                .flatten()
                .any(|&ink| ink == quad.border_color))
            && (width - height).abs() < 0.5
            && widths.top.0 / scale >= 1.5
        {
            count += 1;
            continue;
        }
        let ink = quad.border_color;
        if height > CARD_MIN_HEIGHT && width > CARD_MIN_WIDTH {
            assert_eq!(
                quad.border_color, theme.muted_frame,
                "{name}: card frame must use muted_frame"
            );
        }
        let slot = if (ink == theme.muted_frame || Some(ink) == focused_control) && !disabled {
            None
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
