//! Open and Save mount their actual rails, filename field, filter and answer controls.
use super::tests::fixture::fixture;
use crate::presentation::frame_gate;
use gpui::{px, size, TestAppContext};

fn check(cx: &mut TestAppContext, saving: bool) {
    let mut fixture = fixture(
        cx,
        if saving {
            r#"{"mode":"save","name":"notes.txt","filters":[{"label":"Text","globs":["*.txt"]}]}"#
        } else {
            r#"{"filters":[{"label":"Text","globs":["*.txt"]}]}"#
        },
        None,
    );
    fixture.update(|picker, _| picker.drawn.arm());
    let theme = frame_gate::theme();
    fixture.cx.simulate_resize(size(px(1100.), px(700.)));
    for radius in [0., 8., 13.] {
        fixture.cx.update(|_, cx| {
            cx.set_global(theme);
            cx.set_global(crate::compositor::Corner(radius));
        });
        frame_gate::capture(&mut fixture.cx);
        let focus = fixture.read(|picker| picker.focus.clone());
        fixture.cx.update(|window, cx| window.focus(&focus, cx));
        frame_gate::capture(&mut fixture.cx);
        let (scale, quads) = frame_gate::capture(&mut fixture.cx);
        let names = if saving {
            &[
                "picker-new-folder",
                "pk1-filename",
                "picker-file-type",
                "picker-cancel",
                "picker-answer",
            ][..]
        } else {
            &["picker-file-type", "picker-cancel", "picker-answer"][..]
        };
        for name in names {
            let bounds = fixture.cx.debug_bounds(name).expect(name).scale(scale);
            let fill = quads
                .iter()
                .find(|quad| quad.bounds == bounds && quad.background.as_solid().is_some())
                .expect(name);
            assert_eq!(fill.border_widths.top.0, 0., "{name}");
            assert_eq!(fill.border_widths.left.0, 0., "{name}");
            assert_eq!(fill.corner_radii.top_right.0 == 0., radius == 0., "{name}");
        }
    }
}

#[gpui::test]
fn vf_frames_picker_open(cx: &mut TestAppContext) {
    check(cx, false);
}
#[gpui::test]
fn vf_frames_picker_save(cx: &mut TestAppContext) {
    check(cx, true);
}

fn palette(f: &mut super::tests::fixture::Fixture) -> crate::list::Palette {
    f.cx.update(|window, cx| {
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        crate::list::Palette::inherited(&window.text_style(), theme)
    })
}

fn wash(f: &mut super::tests::fixture::Fixture, id: &'static str) -> f64 {
    use crate::palette::color;
    let ground = color(palette(f).background);
    let (scale, quads) = frame_gate::capture(&mut f.cx);
    let bounds = f.cx.debug_bounds(id).unwrap().scale(scale);
    let own = || quads.iter().filter(|quad| quad.bounds == bounds);
    let controls = palette(f).controls;
    let accent_width = if id == "picker-answer" { 1. } else { 2. };
    assert!(
        own().all(|quad| {
            quad.border_widths.top.0 == 0.
                || quad.border_color == controls.bezel
                || (quad.border_color == controls.focus
                    && quad.border_widths
                        == gpui::Edges::all(gpui::ScaledPixels(accent_width * scale)))
        }),
        "{id}"
    );
    own()
        .filter_map(|quad| quad.background.as_solid())
        .map(|fill| flea::theme::ratio(color(fill).over(ground), ground))
        .fold(1., f64::max)
}

#[gpui::test]
fn enabled_answer_and_cancel_wash_on_hover_and_press(cx: &mut TestAppContext) {
    use gpui::{point, Modifiers, MouseButton};
    let mut f = fixture(cx, r#"{"folder":"/d/sub"}"#, None);
    super::pointer_tests::seed(&mut f);
    assert!(f.read(|picker| picker.can_accept()));
    for id in ["picker-cancel", "picker-answer"] {
        let rest = wash(&mut f, id);
        let at = f.cx.debug_bounds(id).unwrap().center();
        f.cx.simulate_mouse_move(at, None, Modifiers::none());
        let hover = wash(&mut f, id);
        f.cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        let press = wash(&mut f, id);
        assert!(
            rest < hover && hover < press,
            "{id}: {rest}, {hover}, {press}"
        );
        let outside = point(px(1.), px(1.));
        f.cx.simulate_mouse_move(outside, Some(MouseButton::Left), Modifiers::none());
        f.cx.simulate_mouse_up(outside, MouseButton::Left, Modifiers::none());
        assert_eq!(wash(&mut f, id), rest);
    }
}

#[gpui::test]
fn filter_stays_pressed_until_dismissal_and_disabled_controls_stay_inert(cx: &mut TestAppContext) {
    use gpui::{point, Modifiers, MouseButton};
    let mut f = fixture(
        cx,
        r#"{"folder":"/d/sub","filters":[{"label":"Text","globs":["*.txt"]}]}"#,
        None,
    );
    super::pointer_tests::seed(&mut f);
    f.cx.update(|window, _| window.activate_window());
    let id = "picker-file-type";
    let rest = wash(&mut f, id);
    let at = f.cx.debug_bounds(id).unwrap().center();
    f.cx.simulate_mouse_move(at, None, Modifiers::none());
    let hover = wash(&mut f, id);
    f.cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    let pressed = wash(&mut f, id);
    assert!(
        rest < hover && hover < pressed,
        "{rest}, {hover}, {pressed}"
    );
    f.cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    f.cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::none());
    assert!(wash(&mut f, id) > hover);
    assert!(f.read(|picker| picker.chrome.menu_view.is_some()));
    f.cx.simulate_keystrokes("escape");
    let palette = palette(&mut f);
    let focused = flea::theme::ratio(
        crate::palette::color(palette.controls.secondary_focus[0]),
        crate::palette::color(palette.background),
    );
    assert_eq!(wash(&mut f, id), focused);

    f.update(|picker, cx| picker.accept(cx));
    assert!(f.read(|picker| picker.accept_state().submitting()));
    for id in ["picker-file-type", "picker-answer"] {
        let rest = wash(&mut f, id);
        let at = f.cx.debug_bounds(id).unwrap().center();
        f.cx.simulate_mouse_move(at, None, Modifiers::none());
        assert_eq!(wash(&mut f, id), rest);
        f.cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        assert_eq!(wash(&mut f, id), rest);
        f.cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    }
    assert!(f.read(|picker| picker.chrome.menu_view.is_none()));
}

#[gpui::test]
fn backend_failure_closes_open_filter_and_new_folder_paints_enabled_washes(
    cx: &mut TestAppContext,
) {
    use gpui::{point, Modifiers, MouseButton};
    let mut f = fixture(
        cx,
        r#"{"mode":"save","folder":"/d/sub","name":"notes.txt","filters":[{"label":"Text","globs":["*.txt"]}]}"#,
        None,
    );
    super::pointer_tests::seed(&mut f);

    let id = "picker-new-folder";
    let rest = wash(&mut f, id);
    assert_eq!(rest, wash(&mut f, "picker-cancel"));
    let at = f.cx.debug_bounds(id).unwrap().center();
    f.cx.simulate_mouse_move(at, None, Modifiers::none());
    let hover = wash(&mut f, id);
    f.cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    let press = wash(&mut f, id);
    assert!(
        rest < hover && hover < press,
        "{id}: {rest}, {hover}, {press}"
    );
    let outside = point(px(1.), px(1.));
    f.cx.simulate_mouse_move(outside, Some(MouseButton::Left), Modifiers::none());
    f.cx.simulate_mouse_up(outside, MouseButton::Left, Modifiers::none());
    assert_eq!(wash(&mut f, id), rest);

    let filter = f.cx.debug_bounds("picker-file-type").unwrap().center();
    f.cx.simulate_mouse_move(filter, None, Modifiers::none());
    f.cx.simulate_mouse_down(filter, MouseButton::Left, Modifiers::none());
    f.cx.simulate_mouse_up(filter, MouseButton::Left, Modifiers::none());
    assert!(f.read(|picker| picker.chrome.menu_view.is_some()));

    let before_chip = f.read(|picker| picker.listing.chip);
    f.update(|picker, cx| picker.backend_failed(cx));
    assert!(f.read(|picker| { picker.chrome.menu_view.is_none() && picker.chrome.menu.is_none() }));
    f.cx.run_until_parked_with_frame();
    assert!(f.cx.debug_bounds("pk2-chip-menu").is_none());
    let cancel_focused = |f: &mut super::tests::fixture::Fixture| {
        let cancel = f.read(|picker| picker.chrome.cancel.clone());
        f.cx.update(|window, _| cancel.is_focused(window))
    };
    assert!(
        cancel_focused(&mut f),
        "disabling the focused filter moves keyboard focus to Cancel"
    );
    assert_eq!(
        f.read(|picker| picker.chrome.focused),
        Some("picker-cancel")
    );
    f.update(|picker, cx| picker.choose_filter(0, cx));
    assert_eq!(f.read(|picker| picker.listing.chip), before_chip);

    let stops = f
        .picker
        .read_with(&f.cx, |picker, cx| picker.focus_stops(cx));
    let filter_focus = f.read(|picker| picker.chrome.filter.clone());
    let folder_focus = f.read(|picker| picker.chrome.new_folder.clone());
    assert!(!stops.contains(&filter_focus));
    assert!(!stops.contains(&folder_focus));

    let disabled_rest = wash(&mut f, id);
    f.cx.simulate_mouse_move(at, None, Modifiers::none());
    assert_eq!(wash(&mut f, id), disabled_rest);
    f.cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    assert_eq!(wash(&mut f, id), disabled_rest);
    f.cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    assert!(f.read(|picker| picker.chrome.folder.is_none()));
    assert!(
        cancel_focused(&mut f),
        "clicking disabled New Folder leaves keyboard focus on Cancel"
    );
}

#[gpui::test]
fn tab_ring_omits_navigation_buttons_while_the_toolbar_is_disabled(cx: &mut gpui::TestAppContext) {
    let mut f = super::tests::fixture::fixture(cx, "{}", None);
    let picker = f.picker.clone();
    picker.update(&mut f.cx, |picker, cx| {
        picker.chrome.history.push("/work".to_owned());
        picker.listing.location = "/work/folder".to_owned();
        let contains_navigation = |picker: &super::Picker, cx: &gpui::App| {
            let stops = picker.focus_stops(cx);
            [
                stops.contains(&picker.chrome.back),
                stops.contains(&picker.chrome.up),
            ]
        };
        assert_eq!(contains_navigation(picker, cx), [true, true]);
        picker.chrome.menu = Some(0);
        assert_eq!(contains_navigation(picker, cx), [false, false]);
        picker.chrome.menu = None;
        picker.backend_failed(cx);
        assert!(
            picker.can_go_back(),
            "the failed backend leaves navigation history"
        );
        assert_eq!(contains_navigation(picker, cx), [false, false]);
    });
}

#[gpui::test]
fn disabled_navigation_buttons_hand_off_focus_and_ignore_enter(cx: &mut gpui::TestAppContext) {
    let mut f = super::tests::fixture::fixture(cx, "{}", None);
    f.update(|picker, cx| {
        picker.chrome.history.push("/work".to_owned());
        picker.listing.location = "/work/folder".to_owned();
        cx.notify();
    });
    f.cx.run_until_parked();

    let (back, up, cancel, list) = f.read(|picker| {
        (
            picker.chrome.back.clone(),
            picker.chrome.up.clone(),
            picker.chrome.cancel.clone(),
            picker.focus.clone(),
        )
    });
    // Closing the toolbar for a menu hands Back focus back to the listing, and Enter stays inert.
    f.cx.update(|window, cx| window.focus(&back, cx));
    f.update(|picker, _| picker.chrome.menu = Some(0));
    let enter = gpui::KeyDownEvent {
        keystroke: gpui::Keystroke::parse("enter").unwrap(),
        is_held: false,
        prefer_character_input: false,
    };
    let history_before = f.read(|picker| picker.chrome.history.len());
    f.cx.update(|window, cx| {
        f.picker.update(cx, |picker, cx| {
            assert!(picker.control_key(&enter, window, cx));
        });
    });
    assert_eq!(f.read(|picker| picker.chrome.history.len()), history_before);
    f.cx.update(|window, cx| window.draw(cx));
    assert!(f.cx.update(|window, _| list.is_focused(window)));

    // Backend failure disables Up and moves focus to Cancel rather than the broken listing.
    f.update(|picker, _| picker.chrome.menu = None);
    f.cx.update(|window, cx| window.focus(&up, cx));
    f.update(|picker, cx| picker.backend_failed(cx));
    let location_before = f.read(|picker| picker.listing.location.clone());
    f.cx.update(|window, cx| {
        f.picker.update(cx, |picker, cx| {
            assert!(picker.control_key(&enter, window, cx));
        });
    });
    assert_eq!(
        f.read(|picker| picker.listing.location.clone()),
        location_before
    );
    f.cx.update(|window, cx| window.draw(cx));
    assert!(f.cx.update(|window, _| cancel.is_focused(window)));
}
