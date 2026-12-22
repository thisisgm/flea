//! Picker filter menus mount and retire on the frame that handles the input.
use super::{
    pointer_tests::seed,
    tests::fixture::{fixture, Fixture},
};
use gpui::{Modifiers, TestAppContext};

fn press_trigger(f: &mut Fixture) {
    let trigger = f.cx.debug_bounds("picker-file-type").unwrap().center();
    f.cx.simulate_click(trigger, Modifiers::none());
    f.cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

#[gpui::test]
fn filter_menu_opens_closes_and_reopens_on_frame_one(cx: &mut TestAppContext) {
    for reduced in [false, true] {
        let mut f = fixture(
            cx,
            r#"{"folder":"/d/sub","filters":[{"label":"Text","globs":["*.txt"]}]}"#,
            None,
        );
        f.cx.update(|_, cx| cx.set_reduce_motion(reduced));
        seed(&mut f);
        press_trigger(&mut f);
        let first = f.read(|picker| picker.chrome.menu_view.clone()).unwrap();
        let initial = f.cx.debug_bounds("picker-filter-menu").unwrap();
        press_trigger(&mut f);
        assert!(f.read(|picker| picker.chrome.menu_view.is_none()));
        assert!(f.cx.debug_bounds("picker-filter-menu").is_none());
        press_trigger(&mut f);
        assert_ne!(
            f.read(|picker| picker.chrome.menu_view.clone()),
            Some(first)
        );
        assert_eq!(f.cx.debug_bounds("picker-filter-menu"), Some(initial));
    }
}
