use super::*;

#[test]
fn stock_hig_floors_on_rendered_grounds() {
    let fixture = stock_fixture();
    let palettes = fixture.get("palettes").unwrap().as_object().unwrap();
    assert_eq!(palettes.len(), 23);
    for (name, spec) in palettes {
        let t = Theme::from_text(spec.as_str().unwrap());
        let rgb = |ink| color(ink).quantized();
        let check = |role: &str, ink: Hsla, base: Color, floor: f64| {
            let value = ratio(color(ink).over(base).quantized(), base);
            assert!(
                value >= floor,
                "{name} {role} {ink:?} over {base:?}: {value} < {floor}"
            );
        };
        for base in [t.background, t.surface] {
            let c = Colors::for_theme(t, base, t.foreground);
            let bg = rgb(base);
            let row = bg.mix(rgb(t.foreground), 0.08).quantized();
            for ground in [bg, row] {
                for ink in [c.fg, c.bright, t.foreground, t.foreground_bright] {
                    check("primary", ink, ground, 7.);
                }
                for ink in [t.metadata_frame, t.metadata, t.muted, c.muted] {
                    check("metadata", ink, ground, 5.5);
                }
                for ink in [c.off, c.focus, t.muted_frame, t.accent_frame] {
                    check("icon", ink, ground, 3.5);
                }
                check("quiet", c.quiet, ground, 3.);
                check("well", c.well, ground, 1.25);
            }
            check("thumb", c.fg.opacity(crate::controls::THUMB), bg, 3.);
            for ink in [c.focus, c.off] {
                for tint in [t.accent, t.foreground] {
                    check("cursor", ink, bg.mix(rgb(tint), 0.18).quantized(), 3.5);
                }
            }
            check("bezel", c.bezel, bg, 3.);
            check("rail wash", c.rail_wash, rgb(t.surface), 1.17);
            check("rail edge", c.rail_quiet, rgb(c.rail_wash), 3.);
            check("pane edges", c.focus, rgb(c.quiet), 2.);
            check("rail edges", c.focus, rgb(c.rail_quiet), 2.);
            assert_eq!(c.field_border(true), c.bezel);
            assert_eq!(c.field_border(false), c.bezel);
            if bg.luminance() > rgb(t.foreground).luminance() {
                assert!(rgb(c.field_focus).luminance() > 0.999, "{name}");
                assert!(
                    rgb(c.field).luminance() >= rgb(t.surface).luminance(),
                    "{name}"
                );
                assert!(
                    ratio(rgb(c.field), color(c.secondary[0]).quantized()) >= 1.15,
                    "{name}"
                );
            }
            assert!(rgb(c.field_focus).luminance() > 0., "{name}");
            for field in [c.field, c.field_focus] {
                check("field", c.fg, rgb(field), 7.);
                check("placeholder", c.control_ink, rgb(field), 5.5);
                check("caret", c.focus, rgb(field), 3.5);
            }
            assert_eq!((c.pill, c.pill_ink), (c.focus, c.on_accent));
            check("pill", c.pill, rgb(c.well), 3.);
            check("pill label", c.pill_ink, rgb(c.pill), 7.);
            check("idle", c.idle, rgb(c.well), 5.5);
            assert_eq!(c.primary[0], c.focus);
            assert!(c.primary.windows(2).all(|pair| pair[0] != pair[1]));
            check("solid ink", c.on_accent, rgb(c.focus), 7.);
            for (primary, destructive) in
                [(true, false), (false, false), (true, true), (false, true)]
            {
                for (hovered, pressed) in [(false, false), (true, false), (true, true)] {
                    for focused in [false, true] {
                        let state = ButtonState {
                            primary,
                            destructive,
                            hovered,
                            pressed,
                            focused,
                            ..Default::default()
                        };
                        let paint = button_paint(c, state);
                        let plate = color(paint.ground).over(bg).quantized();
                        if !destructive && !primary {
                            check("plate", paint.ground, rgb(t.surface), 1.08);
                        }
                        check(
                            "button",
                            paint.label,
                            plate,
                            if destructive && !focused {
                                5.5
                            } else if primary || destructive {
                                4.61
                            } else {
                                7.
                            },
                        );
                        let bezel =
                            (!primary && !destructive && !focused).then_some((c.bezel, 1., 5., 0.));
                        assert_eq!(paint.frame(8.), bezel);
                        let disabled = button_paint(
                            c,
                            ButtonState {
                                disabled: true,
                                ..state
                            },
                        );
                        assert_eq!(disabled.ground, c.fg.opacity(0.04));
                        assert!(disabled.frame(8.).is_none());
                    }
                }
            }
            let (rest, played) = track(base, t.accent_frame);
            check("remaining", rest, bg, 3.);
            check("played", played, rgb(rest), 3.);
            check("handle", played, bg, 3.);
            check(
                "archive overflow",
                crate::palette::small_label(base, t.muted),
                bg,
                5.5,
            );
            check("nearby server", c.fg, row, 7.);
        }
    }
}
