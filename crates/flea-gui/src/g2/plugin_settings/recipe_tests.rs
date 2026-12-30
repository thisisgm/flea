//! Ring-free choices: no option border or ring, strict square corners at a zero radius, concentric ones otherwise,
//! a focus edge and inks that clear their grounds, and borderless swatches on a stepped pick.
use super::choice_tests::{draw, drawn, index_of, opened_from, plugin_from, COLOR, EXAMPLE};
use super::page_tests::go;
use super::recipe::corners;
use super::seam::Tokens;
use crate::controls::EDGE;
use flea::theme::ratio;
use gpui::{px, Bounds, ScaledPixels, TestAppContext};

fn themes() -> Vec<Tokens> {
    [
        crate::palette::Theme::default(),
        crate::palette::Theme::from_text(crate::window::settings::ink_tests::SPLIT),
    ]
    .into_iter()
    .map(|theme| {
        let palette = crate::list::Palette::inherited(&gpui::TextStyle::default(), theme);
        Tokens::on_surface(&palette, theme)
    })
    .collect()
}

#[test]
fn corners_are_square_at_zero_and_concentric_otherwise() {
    assert_eq!(corners(0.), (0., 0.));
    assert_eq!(corners(8.), (8., 5.));
    assert_eq!(corners(2.), (2., 0.));
}

#[test]
fn the_focus_edge_and_option_inks_clear_their_grounds() {
    let color = crate::palette::color;
    for tokens in themes() {
        let (ground, rest) = (tokens.focus_ground_solid(), color(tokens.row_ground(false)));
        let edge = color(tokens.controls.focus);
        assert!(ratio(edge, ground) >= 3. && ratio(edge, rest) >= 3.);
        let well = tokens.controls.segments;
        let (floor, pill) = (color(well.well), color(well.thumb));
        assert!(ratio(pill, floor) >= 1.25, "the pill lifts from the well");
        assert!(ratio(color(well.idle), floor) >= 4.8);
        assert!(ratio(color(well.thumb_ink), pill) >= 4.5);
        assert_eq!(
            (well.well.a, well.thumb.a),
            (1., 1.),
            "the well and pill are opaque"
        );
    }
}

#[test]
fn a_picked_cell_and_the_preview_card_step_off_their_grounds() {
    let color = crate::palette::color;
    for tokens in themes() {
        for focused in [false, true] {
            let ground = tokens.row_ground(focused);
            let lifted = tokens.lifted(ground);
            assert_eq!(lifted.a, 1., "the picked cell is opaque");
            assert!(
                ratio(color(lifted), color(ground)) >= 1.3,
                "the picked cell lifts from its row, focused {focused}"
            );
        }
        let card = tokens.showcase();
        assert_eq!(card.a, 1., "the preview card is opaque");
        assert_ne!(
            color(card),
            color(tokens.row_ground(false)),
            "the preview card steps off the surface"
        );
    }
}

#[test]
fn preview_captions_clear_text_contrast_on_stock_themes() {
    use crate::palette::{color, Theme};

    let fixture = flea::jsondoc::parse(include_str!(
        "../../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    let palettes = fixture.get("palettes").unwrap().as_object().unwrap();
    for (name, text) in palettes {
        let theme = Theme::from_text(text.as_str().unwrap());
        let palette = crate::list::Palette::inherited(&gpui::TextStyle::default(), theme);
        let tokens = Tokens::on_surface(&palette, theme);
        let ground = color(tokens.showcase()).quantized();
        let ink = color(tokens.showcase_ink()).over(ground).quantized();
        let contrast = ratio(ink, ground);
        assert!(contrast >= 4.5, "{name}: {contrast:.3}:1");
    }
}

fn inside(quad: &Bounds<ScaledPixels>, chip: &Bounds<ScaledPixels>) -> bool {
    quad.left() >= chip.left()
        && quad.right() <= chip.right()
        && quad.top() >= chip.top()
        && quad.bottom() <= chip.bottom()
}

// Every option and sample at both radii: no border on an option, and square pills and samples at zero.
#[gpui::test]
fn options_draw_no_ring_and_keep_strict_corners(cx: &mut TestAppContext) {
    let (pane, wire, mut cx) = opened_from(cx, plugin_from(EXAMPLE, None), 462., 1400.);
    let index = index_of(&pane, &mut cx, COLOR);
    cx.update(|_, cx| pane.update(cx, |pane, _| go(&mut pane.page, &wire, COLOR)));
    for radius in [0., 8.] {
        cx.update(|_, cx| pane.update(cx, |pane, cx| pane.set_tokens(pane.tokens(), radius, cx)));
        draw(&mut cx);
        let row = drawn(&pane, &mut cx, &format!("row:{COLOR}")).expect("the accent row is drawn");
        let chips: Vec<_> = (0..13)
            .map(|n| {
                drawn(&pane, &mut cx, &format!("chip-all:{index}:{n}"))
                    .expect("each option is drawn")
            })
            .collect();
        cx.update(|window, _| {
            let factor = window.scale_factor();
            let zero = px(0.).scale(factor);
            let quads = window.painted_quads();
            let row = row.scale(factor);
            let edges: Vec<_> = quads
                .iter()
                .filter(|q| {
                    q.bounds.left() == row.left() && q.bounds.size.width == px(EDGE).scale(factor)
                })
                .collect();
            assert_eq!(edges.len(), 1, "one focus edge beside the row");
            assert_eq!(
                edges[0].bounds.size.height, row.size.height,
                "the edge spans header and well"
            );
            for (n, chip) in chips.iter().enumerate() {
                let chip = chip.scale(factor);
                for quad in quads.iter().filter(|q| inside(&q.bounds, &chip)) {
                    let size = quad.bounds.size;
                    let sample = size.width == size.height && size.width < chip.size.height;
                    let corner = quad.corner_radii.top_left;
                    let widths = quad.border_widths;
                    assert!(
                        [widths.top, widths.right, widths.bottom, widths.left] == [zero; 4],
                        "cell {n} and its swatch draw no border or ring at radius {radius}"
                    );
                    if sample {
                        assert_eq!(
                            corner == zero,
                            radius == 0.,
                            "sample {n} at radius {radius}"
                        );
                        continue;
                    }
                    if radius == 0. {
                        assert!(
                            corner == zero && quad.corner_radii.bottom_right == zero,
                            "option {n}"
                        );
                    }
                }
            }
        });
    }
}
