//! An open chooser follows settings changes to the text size, highlight today and the compositor reading.
use super::tests::fixture::fixture;
use crate::window::settings::store::{Update, Worker};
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
    let face =
        f.cx.update(|_, cx| cx.global::<crate::list::Typeface>().clone());
    assert_eq!(
        face.base,
        gpui::px(20.),
        "the chooser's face takes the 20 px stop"
    );
    let listing = f.read(|picker| picker.browse.listing.clone());
    super::settings_parity_tests::draw(&mut f);
    f.cx.update(|_, cx| {
        let state = listing.read(cx).drawn();
        assert_eq!(
            state.typeface.base,
            gpui::px(20.),
            "the chooser's listing takes the new face"
        );
        let mut normal = crate::list::ListState::new(face.clone());
        normal.density = crate::list::Density::Normal;
        assert_eq!(
            state.drawn.metrics.row,
            normal.file_metrics().row,
            "the chooser's rows measure at the new text size"
        );
    });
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
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    let (send, updates) = async_channel::unbounded();
    let (writes, _queue) = std::sync::mpsc::channel();
    f.update(|picker, cx| picker.watch_settings(Worker { writes, updates }, cx));
    for (animations, corner) in [(false, 6.), (true, 6.), (true, 0.)] {
        send.try_send(Update::Compositor(crate::compositor::Reading {
            corner,
            animations,
        }))
        .unwrap();
        f.cx.run_until_parked();
        f.cx.update(|_, cx| {
            assert_eq!(crate::motion::hyprland_animates(cx), animations);
            assert_eq!(cx.global::<crate::compositor::Corner>().0, corner);
        });
    }
}
