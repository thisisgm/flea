//! Every rounded surface is painted with the same compositor value at zero and eight.
use crate::list::Metrics;
use crate::path::field;
use crate::presentation::frame_gate::{self, theme};
use crate::state::Shell;
use gpui::{
    prelude::*, AppContext, Context, Entity, Quad, Render, Subscription, TestAppContext,
    VisualTestContext, Window,
};

mod chrome;
mod dialogs;
mod network;
mod operations;
mod pictures;
mod settings;

// A divider a pixel thick or less has no room for a corner, so it draws square at any compositor value.
const HAIRLINE: f32 = 1.;
const PATH_FIELD_HEIGHT: f32 = Metrics::BAR_HEIGHT - field::TOP - field::BOTTOM;

fn painted(cx: &mut VisualTestContext) -> (f32, Vec<Quad>) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        (window.scale_factor(), window.painted_quads())
    })
}

pub(crate) fn assert_field_fill(
    cx: &mut VisualTestContext,
    selector: &'static str,
    ink: gpui::Hsla,
) {
    let (scale, quads) = painted(cx);
    let bounds = cx.debug_bounds(selector).unwrap().scale(scale);
    assert!(
        quads.iter().any(|quad| {
            quad.bounds == bounds
                && quad.background.as_solid() == Some(ink)
                && quad.border_widths.top.0 == 0.
        }),
        "{selector} must paint {ink:?} without a frame"
    );
}

fn frames(
    name: &str,
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    corner: f32,
    checks: &[f32],
) {
    // The first frame is the corner the surface took at mount, before any live update.
    for (index, value) in [corner, 8. - corner, corner].into_iter().enumerate() {
        if index > 0 {
            update(shell, cx, value);
        }
        assert_frames(name, cx, value, checks);
    }
}

// Tag marks are round on every surface; only an unframed swatch in an exact tag ink is excused from square.
fn settings_tag_mark(name: &str, quad: &Quad, scale: f32, theme: &crate::palette::Theme) -> bool {
    let side = flea::ui_logic_rail_places::tags::SWATCH_SIZE * scale;
    let (radii, widths) = (quad.corner_radii, quad.border_widths);
    name == "settings-places"
        && quad.bounds.size.width.0 == side
        && quad.bounds.size.height.0 == side
        && [
            radii.top_left,
            radii.top_right,
            radii.bottom_left,
            radii.bottom_right,
        ]
        .iter()
        .all(|radius| radius.0 == side / 2.)
        && [widths.top, widths.right, widths.bottom, widths.left]
            .iter()
            .all(|width| width.0 == 0.)
        && quad
            .background
            .as_solid()
            .is_some_and(|fill| theme.tag_menu_inks.iter().any(|ink| ink.alpha(1.) == fill))
}

fn assert_frames(name: &str, cx: &mut VisualTestContext, corner: f32, checks: &[f32]) {
    let (scale, quads) = painted(cx);
    assert!(!quads.is_empty(), "{name} must paint");
    let theme = cx.read(|cx| *cx.global::<crate::palette::Theme>());
    let colors = [theme.background, theme.surface]
        .map(|ground| crate::controls::Colors::for_theme(theme, ground, theme.foreground));
    let check_inks = colors.map(|c| {
        [
            c.off,
            c.disabled_ink,
            crate::controls::checkbox_border(c, false),
        ]
    });
    let bezels = colors.map(|c| [c.bezel, c.focus, c.urgent]);
    let mut count = 0;
    let mut wrong_radius = 0;
    for quad in &quads {
        let radii = [
            quad.corner_radii.top_left,
            quad.corner_radii.top_right,
            quad.corner_radii.bottom_left,
            quad.corner_radii.bottom_right,
        ];
        if corner == 0. && !settings_tag_mark(name, quad, scale, &theme) {
            assert!(
                radii.iter().all(|radius| radius.0 == 0.),
                "{name} must paint square: {quad:?}"
            );
        }
        let widths = [
            quad.border_widths.top,
            quad.border_widths.right,
            quad.border_widths.bottom,
            quad.border_widths.left,
        ];
        // A reserved border that is clear over a clear fill draws nothing, so it is not a frame.
        if !widths.iter().all(|width| width.0 > 0.)
            || (quad.border_color.a == 0. && quad.background.is_transparent())
        {
            continue;
        }
        let w = quad.bounds.size.width.0 / scale;
        let h = quad.bounds.size.height.0 / scale;
        let check = checks
            .iter()
            .any(|side| (w - side).abs() <= 0.5 && (h - side).abs() <= 0.5);
        let path_field =
            name == "path-entry-and-jump-popup" && (h - PATH_FIELD_HEIGHT).abs() <= 0.5;
        if bezels.iter().flatten().any(|&b| quad.border_color == b) {
            assert!(widths[0].0 == scale || widths[0].0 == 2. * scale);
            assert!(widths.iter().all(|&width| width == widths[0]));
            count += usize::from(path_field || name == "rail-rename-field");
            let expected =
                [crate::controls::control_radius(corner, crate::controls::Radius::Standard); 4];
            assert_eq!(radii.map(|r| r.0 / scale), expected, "{name}");
            continue;
        }
        let expected = if w <= HAIRLINE || h <= HAIRLINE {
            0.
        } else if name == "chrome-focus-ring" {
            crate::controls::control_radius(corner, crate::controls::Radius::Standard)
        } else if (w - h).abs() < 0.5
            && check_inks
                .iter()
                .flatten()
                .any(|&ink| quad.border_color == ink)
        {
            crate::controls::control_radius(corner, crate::controls::Radius::Small)
        } else if check || path_field || h < 24. {
            corner / 2.
        } else {
            corner
        };
        let actual = radii.map(|radius| radius.0 / scale);
        if !actual.iter().all(|radius| (radius - expected).abs() < 0.01) {
            eprintln!("VF_FRAMES violation surface={name} frame={w}x{h} expected_radius={expected} actual={actual:?}");
            wrong_radius += 1;
        }
        count += 1;
    }
    assert_eq!(
        wrong_radius, 0,
        "{name}: every visible card and control frame must follow the compositor"
    );
    if name == "trash-strip-button" {
        assert_eq!(count, 0, "Trash strip buttons paint no frames");
        let tint = cx.read(|cx| {
            cx.global::<crate::palette::Theme>()
                .foreground
                .opacity(0.04)
        });
        let radius = gpui::ScaledPixels(
            crate::controls::control_radius(corner, crate::controls::Radius::Standard) * scale,
        );
        for id in ["trash-restore", "trash-empty"] {
            let bounds = cx
                .debug_bounds(id)
                .expect("disabled action is laid out")
                .scale(scale);
            assert!(
                quads
                    .iter()
                    .any(|quad| bounds.intersect(&quad.bounds) == quad.bounds
                        && quad.bounds.size.width == bounds.size.width
                        && quad.bounds.center() == bounds.center()
                        && quad.background.as_solid() == Some(tint)
                        && quad.corner_radii == gpui::Corners::all(radius)),
                "{id} paints the shared disabled fill"
            );
        }
        println!("M9_CORNER surface={name} corner={corner} fills=2 PASS");
        return;
    }
    if name == "chrome-focus-ring" {
        let colors = crate::controls::Colors::for_theme(theme, theme.background, theme.foreground);
        let radius = gpui::ScaledPixels(
            crate::controls::control_radius(corner, crate::controls::Radius::Standard) * scale,
        );
        let radii = gpui::Corners::all(radius);
        let plate = quads
            .iter()
            .find(|quad| {
                quad.background.as_solid() == Some(colors.secondary_focus[0])
                    && quad.corner_radii == radii
            })
            .expect("toolbar focus plate uses four equal corners");
        let frames: Vec<_> = frame_gate::button_borders(plate.bounds, &quads, scale)
            .map(|quad| (quad.bounds, quad.border_color, quad.border_widths))
            .collect();
        let hairline = gpui::Edges::all(gpui::ScaledPixels(scale));
        assert_eq!(
            frames,
            [(plate.bounds, theme.foreground, hairline)],
            "toolbar focus carries one foreground hairline inside its plate"
        );
        return;
    }
    assert!(count > 0, "{name} must paint a complete frame");
    let mut theme = theme;
    if name.starts_with("settings-")
        || name.starts_with("plugins-")
        || name == "keyboard-sheet-and-query"
    {
        // These controls share one frame role across the card and its highlighted rows.
        let ink = crate::g2::settings_pages::Ink::inherited(&Default::default(), theme);
        theme.muted_frame = ink.muted_frame;
        theme.accent_frame = ink.accent_frame;
    }
    frame_gate::assert_inks(name, &quads, scale, theme, corner);
    println!("M9_CORNER surface={name} corner={corner} frames={count} PASS");
}

struct Mounted<V: Render> {
    shell: Entity<Shell>,
    view: Entity<V>,
    _watch: Subscription,
}

impl<V: Render> Render for Mounted<V> {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        gpui::div().size_full().child(self.view.clone())
    }
}

fn mounted<V: Render>(
    cx: &mut TestAppContext,
    corner: f32,
    build: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) -> Entity<V>,
) -> (Entity<Shell>, Entity<V>, &mut VisualTestContext) {
    let (backend, _requests) = crate::backend::Backend::test_channel();
    let (root, cx) = cx.add_window_view(|window, cx| {
        // Frame roles must be distinct, which the default theme's are not.
        cx.set_global(theme());
        let shell = cx.new(|cx| {
            let mut shell = crate::state::tests::shell_with(backend, cx);
            shell.launch.settings.data = flea::uischema::defaults();
            shell
        });
        // The compositor answers before the surface mounts, as in production.
        let view = shell.update(cx, |shell, cx| {
            shell.receive_settings(
                crate::window::settings::store::Update::corner(corner),
                window,
                cx,
            );
            build(shell, window, cx)
        });
        let watch = cx.observe(&shell, |_, _, cx| cx.notify());
        Mounted {
            shell,
            view,
            _watch: watch,
        }
    });
    let (shell, view) = root.read_with(cx, |root, _| (root.shell.clone(), root.view.clone()));
    (shell, view, cx)
}

fn update(shell: &Entity<Shell>, cx: &mut VisualTestContext, corner: f32) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.receive_settings(
                crate::window::settings::store::Update::corner(corner),
                window,
                cx,
            );
        })
    });
}

fn all(cx: &mut TestAppContext, corner: f32) {
    settings::check(cx, corner);
    dialogs::check(cx, corner);
    chrome::check(cx, corner);
    network::check(cx, corner);
}

#[gpui::test]
fn m9_corner_vf_frames_all_surfaces_square(cx: &mut TestAppContext) {
    all(cx, 0.);
}

#[gpui::test]
fn m9_corner_vf_frames_all_surfaces_rounded(cx: &mut TestAppContext) {
    all(cx, 8.);
}

struct ClearBorderOverFill;
impl Render for ClearBorderOverFill {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // A styled div paints its fill and its border as two quads, so only a direct paint carries both.
        gpui::canvas(
            |_, _, _| {},
            |bounds, _, window, _| {
                window.paint_quad(gpui::quad(
                    bounds,
                    gpui::px(3.),
                    theme().foreground,
                    gpui::px(1.),
                    gpui::transparent_black(),
                    gpui::BorderStyle::Solid,
                ))
            },
        )
        .size(gpui::px(100.))
    }
}

#[gpui::test]
#[should_panic(expected = "every visible card and control frame must follow the compositor")]
fn vf_frames_clear_border_over_a_fill_is_still_checked(cx: &mut TestAppContext) {
    let (_, _, cx) = mounted(cx, 8., |_, _, cx| cx.new(|_| ClearBorderOverFill));
    assert_frames("clear-border-over-fill", cx, 8., &[]);
}
