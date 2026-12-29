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
        let (chrome, cx) = painted(cx, View::List);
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
                chrome.update(cx, |chrome, _| chrome.inputs.view = active);
                assert_eq!(
                    plates(&chrome, cx),
                    [],
                    "{name}, glassy={glassy}, {active:?}"
                );
                chrome.read_with(cx, |chrome, _| {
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
