use super::input::selected_ink;
use crate::palette::Theme;

#[test]
fn dark_selection_lifts_muted_ink_and_keeps_heading_brighter() {
    let mut theme = Theme::default();
    theme.surface.l = 0.2;
    theme.muted.l = 0.55;
    theme.foreground.l = 0.78;
    theme.foreground_bright.l = 0.92;

    let muted = selected_ink(theme.muted, &theme);
    let body = selected_ink(theme.foreground, &theme);
    let heading = selected_ink(theme.foreground_bright, &theme);
    assert!(muted.l >= 0.86);
    assert!(heading.l > body.l);
    assert!(heading.l <= 0.95);
}

#[test]
fn selected_syntax_keeps_hue_and_saturation_on_dark_and_light_surfaces() {
    let mut theme = Theme::default();
    let inks = [theme.code_inks[0], theme.code_inks[1]];
    assert_ne!(inks[0].h, inks[1].h);
    for surface in [0.2, 0.5, 0.9] {
        theme.surface.l = surface;
        for ink in inks {
            let selected = selected_ink(ink, &theme);
            assert_eq!((selected.h, selected.s, selected.a), (ink.h, ink.s, ink.a));
            let range = if surface < 0.5 {
                0.86..=0.95
            } else {
                0.08..=0.22
            };
            assert!(range.contains(&selected.l));
        }
    }
}
