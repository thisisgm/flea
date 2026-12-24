//! The media strip's inks and fill over every stock palette, on Solid and on glass.
use super::*;
use crate::{
    controls::paint_slider_parts,
    palette::{color, Theme, BLURRED_LIMITS},
    window::glass::{self, Inputs},
};
use flea::theme::ratio;
use gpui::{
    point, prelude::*, px, size, Bounds, Context, TestAppContext, Window,
    WindowBackgroundAppearance,
};

const TEXT: f64 = 4.5;
const MARK: f64 = 3.;

#[gpui::test]
fn stock_media_inks_read_on_the_strip_in_solid_and_glass(cx: &mut TestAppContext) {
    let fixture = flea::jsondoc::parse(include_str!(
        "../../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    let window = cx.add_empty_window();
    window.update(|window, cx| {
        for (name, text) in fixture.get("palettes").unwrap().as_object().unwrap() {
            let text = text.as_str().unwrap();
            let theme = Theme {
                glass: Inputs::resolve(text, "", "", false, true),
                ..Theme::from_text(text)
            };
            cx.set_global(theme);
            glass::mount(window, WindowBackgroundAppearance::Opaque, cx);
            let solid = MediaInk::for_window(window, cx);
            assert_eq!(
                solid,
                MediaInk::solid(&window.text_style(), theme),
                "{name}"
            );
            assert_eq!((solid.well, solid.surface), (theme.surface, theme.surface));

            glass::mount(window, WindowBackgroundAppearance::Transparent, cx);
            let glassy = MediaInk::for_window(window, cx);
            assert!(glassy.well.a < 1., "{name}: the strip lets glass through");
            assert_eq!(
                glassy.surface.a, 1.,
                "{name}: inks are fitted on an opaque color"
            );
            for (mode, ink) in [("solid", solid), ("glass", glassy)] {
                for backdrop in BLURRED_LIMITS {
                    let ground = color(ink.well).over(backdrop).quantized();
                    let on = |ink| ratio(color(ink).quantized(), ground);
                    for (role, ink, floor) in [
                        ("foreground", ink.foreground, TEXT),
                        ("clock", ink.muted, TEXT),
                        ("frame", ink.muted_frame, MARK),
                        ("track", ink.volume.0[0], MARK),
                        ("played", ink.volume.0[1], MARK),
                        ("thumb", ink.volume.1[2], TEXT),
                    ] {
                        let got = on(ink);
                        assert!(got >= floor, "{name} {mode} {role}: {got:.3}");
                    }
                }
            }
        }
    });
}

struct Track(f32);

impl Track {
    fn inks() -> [gpui::Hsla; 3] {
        let theme = Theme::default();
        [theme.muted_frame, theme.accent, theme.foreground]
    }
}

impl Render for Track {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let ground = Theme::default().surface.opacity(self.0);
        gpui::canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let span = Bounds::new(point(px(0.), px(0.)), size(px(120.), px(20.)));
                paint_slider_parts(span, 0.5, 2., 10., ground, Self::inks(), window);
            },
        )
        .size_full()
    }
}

#[gpui::test]
fn a_translucent_strip_leaves_the_handle_gap_undrawn(cx: &mut TestAppContext) {
    let [rest, played, thumb] = Track::inks();
    for alpha in [1., 0.8] {
        let (_, cx) = cx.add_window_view(|_, _| Track(alpha));
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            let scale = window.scale_factor();
            let quads = window.painted_quads();
            let drawn = |ink| {
                let quad = quads
                    .iter()
                    .rfind(|quad| quad.background.as_solid() == Some(ink))?;
                let (left, width) = (quad.bounds.left().0, quad.bounds.size.width.0);
                Some((left / scale, (left + width) / scale))
            };
            let ground = Theme::default().surface.opacity(alpha);
            assert_eq!(drawn(thumb), Some((55., 65.)));
            if alpha < 1. {
                assert_eq!(drawn(ground), None, "no patch over the glass");
                assert_eq!(drawn(played), Some((0., 54.)));
                assert_eq!(drawn(rest), Some((66., 120.)));
            } else {
                assert_eq!(drawn(ground), Some((54., 66.)));
                assert_eq!(drawn(rest), Some((0., 120.)));
            }
            window.remove_window();
        });
    }
}
