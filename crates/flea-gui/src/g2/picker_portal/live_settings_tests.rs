//! An open chooser follows a settings change to the text size, highlight today and Hyprland's animations switch.
use super::tests::fixture::fixture;
use gpui::TestAppContext;

#[gpui::test]
fn an_open_chooser_takes_a_new_text_size(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.update(|_, cx| {
        let fonts = crate::presentation::Fonts::from_sources("", "", "DejaVu Sans".into());
        cx.set_global(fonts.typeface(&flea::jsondoc::Json::Null));
        cx.set_global(fonts);
    });
    let data = flea::uistate::from_file(r#"{"display":{"textSize":{"mode":20}}}"#);
    f.update(|picker, cx| picker.apply_settings(&data, cx));
    let base =
        f.cx.update(|_, cx| cx.global::<crate::list::Typeface>().base);
    assert_eq!(
        base,
        gpui::px(20.),
        "the chooser's face takes the 20 px stop"
    );
}

#[gpui::test]
fn an_open_chooser_marks_today_when_the_setting_turns_on(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    let listing = f.read(|picker| picker.browse.listing.clone());
    for (on, expected) in [(true, true), (false, false)] {
        let data = flea::uistate::from_file(&format!(r#"{{"highlightToday":{on}}}"#));
        f.update(|picker, cx| picker.apply_settings(&data, cx));
        let today = f.cx.update(|_, cx| listing.read(cx).drawn().view.today);
        assert_eq!(today.is_some(), expected, "highlightToday {on}");
    }
}

#[gpui::test]
fn the_settings_worker_compositor_reading_reaches_motion_and_corner(cx: &mut TestAppContext) {
    let f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.update(|_, cx| {
        let reading = crate::compositor::Reading {
            corner: 6.,
            animations: false,
        };
        super::settings::follow_compositor(reading, cx);
        assert!(!crate::motion::hyprland_animates(cx));
        assert_eq!(cx.global::<crate::compositor::Corner>().0, 6.);
        super::settings::follow_compositor(
            crate::compositor::Reading {
                corner: 6.,
                animations: true,
            },
            cx,
        );
        assert!(crate::motion::hyprland_animates(cx));
    });
}
