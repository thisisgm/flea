use super::*;

#[gpui::test]
fn rendered_view_inks_distinguish_the_active_mode_on_solid_and_glass(cx: &mut TestAppContext) {
    use crate::theme_gate::contrast::contrast;
    use crate::window::glass::{self, producers};
    use flea::theme::Material;

    let fixtures = flea::jsondoc::parse(include_str!(
        "../../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    let palettes = fixtures.get("palettes").unwrap();
    for name in ["tokyo-night", "catppuccin-latte"] {
        let colors = palettes.get(name).unwrap().as_str().unwrap();
        let material = flea::theme::Theme::resolve(colors, "", "", None, "monospace");
        let (chrome, mut cx) = painted(cx, View::List);
        cx.simulate_resize(gpui::size(px(1200.), px(40.)));
        for glassy in [false, true] {
            let (palette, grounds) = cx.update(|window, cx| {
                if glassy {
                    glass::test_glassy(window, cx, colors);
                } else {
                    cx.set_global(crate::palette::Theme::from_text(colors));
                }
                let theme = producers::chrome_theme(window, cx);
                let chrome = theme.chrome();
                let mut palette = crate::list::Palette::inherited(&window.text_style(), theme);
                palette.muted_frame = crate::palette::control_ink(chrome, palette.muted_frame);
                let plane = producers::color(producers::Producer::Chrome, chrome, window, cx);
                let grounds = Material::from_colors(&material.colors, true)
                    .backdrops()
                    .map(|backdrop| {
                        crate::palette::role(crate::palette::color(plane).over(backdrop))
                    });
                (palette, grounds)
            });
            for ground in grounds {
                let bright = contrast(palette.mark(true), ground);
                let muted = contrast(palette.mark(false), ground);
                assert!(
                    bright > muted && muted >= 3.,
                    "{name}, glassy={glassy}: active {bright:.2}, inactive {muted:.2}"
                );
            }
            for (_, active) in MODES {
                chrome.update(&mut cx, |chrome, _| chrome.inputs.view = active);
                assert_eq!(
                    plates(&chrome, &mut cx),
                    [],
                    "{name}, glassy={glassy}, {active:?}"
                );
                chrome.read_with(&cx, |chrome, _| {
                    let frame = chrome.frame.borrow();
                    for (index, mode) in MODES {
                        let ink = frame.controls[index].mark_ink.unwrap();
                        assert_eq!(ink, palette.mark(mode == active));
                    }
                });
            }
        }
        cx.update(|window, _| window.remove_window());
    }
}

#[gpui::test]
fn inactive_view_ink_has_contrast_on_hover_and_press(cx: &mut TestAppContext) {
    use crate::theme_gate::contrast::contrast;
    use crate::window::glass;
    use flea::desktop_theme;

    let fixtures = flea::jsondoc::parse(include_str!(
        "../../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    let palettes = fixtures.get("palettes").unwrap();
    let stock = palettes.as_object().unwrap();
    let cases = [
        ("tokyo-night", false, false),
        ("tokyo-night", true, true),
        ("catppuccin-latte", true, true),
    ]
    .into_iter()
    .chain(stock.iter().map(|(name, _)| (name.as_str(), false, true)));
    let (active, _) = MODES[0];
    let (inactive, _) = MODES[1];
    let modifiers = gpui::Modifiers::none();
    let outside = gpui::point(px(600.), px(80.));

    for (name, glassy, omarchy) in cases {
        let colors = palettes.get(name).unwrap().as_str().unwrap();
        let (chrome, mut cx) = painted(cx, View::List);
        cx.update(|window, cx| {
            if glassy {
                glass::test_glassy(window, cx, colors);
            } else if omarchy {
                cx.set_global(crate::palette::Theme::from_text(colors));
            } else {
                let desktop = desktop_theme::Desktop {
                    user: colors,
                    ..Default::default()
                };
                let palette = desktop_theme::resolve(None, false, &desktop, None);
                let (theme, loaded) = crate::palette::Theme::from_desktop_palette(&palette, false);
                assert!(loaded.0);
                cx.set_global(theme);
            }
            window.activate_window();
        });
        cx.run_until_parked();
        cx.simulate_resize(gpui::size(px(1200.), px(40.)));
        assert_eq!(plates(&chrome, &mut cx), []);
        let centre = chrome.read_with(&cx, |chrome, _| {
            chrome.frame.borrow().controls[inactive]
                .bounds
                .unwrap()
                .center()
        });
        let inks = |cx: &mut gpui::VisualTestContext| {
            chrome.read_with(cx, |chrome, _| {
                let frame = chrome.frame.borrow();
                [active, inactive].map(|index| frame.controls[index].mark_ink.unwrap())
            })
        };
        let resting = inks(&mut cx);
        let check = |state, cx: &mut gpui::VisualTestContext| {
            let fills = plates(&chrome, cx);
            let [(slot, ground)] = fills.as_slice() else {
                panic!("{name}, glassy={glassy}, {state}: expected one fill, got {fills:?}");
            };
            assert_eq!(*slot, inactive);
            let [active_ink, inactive_ink] = inks(cx);
            assert_eq!(active_ink, resting[0]);
            assert_ne!(inactive_ink, active_ink, "{name}, glassy={glassy}, {state}");
            let ratio = contrast(inactive_ink, *ground);
            assert!(
                ratio >= 3.5,
                "{name}, glassy={glassy}, {state}: {ratio:.3}:1 < 3.5:1"
            );
        };
        cx.simulate_mouse_move(centre, None, modifiers);
        check("hover", &mut cx);
        cx.simulate_mouse_down(centre, MouseButton::Left, modifiers);
        check("press", &mut cx);
        cx.simulate_mouse_move(outside, MouseButton::Left, modifiers);
        cx.simulate_mouse_up(outside, MouseButton::Left, modifiers);
        assert_eq!(plates(&chrome, &mut cx), []);
        assert_eq!(
            inks(&mut cx),
            resting,
            "{name}, glassy={glassy}: pointer exit"
        );
        cx.update(|window, _| window.remove_window());
    }
}
