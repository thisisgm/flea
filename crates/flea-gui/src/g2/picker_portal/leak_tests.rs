use super::{process::Line, tests::fixture::fixture};
use gpui::{App, TestAppContext};

#[gpui::test]
fn picker_window_releases_after_refusal_and_child_shutdown(cx: &mut TestAppContext) {
    let snapshot = cx.read(App::leak_detector_snapshot);
    let mut f = fixture(cx, "{}", None);
    assert!(!f.update(|picker, cx| picker.window_closed(cx)));
    f.settle(|f| f.quits() == (1, 1));
    assert_eq!(f.written().as_deref(), Some(r#"{"response":1}"#));
    f.checks.say(Line::Stopped);
    f.listing.say(Line::Stopped);
    f.cx.run_until_parked();
    assert_eq!(f.exits.get(), 1);
    assert!(f.update(|picker, cx| picker.window_closed(cx)));

    let picker = f.picker.downgrade();
    f.cx.update(|window, _| window.remove_window());
    drop(f);
    cx.run_until_parked();
    cx.update(|_| {});
    picker.assert_released();
    cx.read(|app| app.assert_no_new_leaks(&snapshot));
}
