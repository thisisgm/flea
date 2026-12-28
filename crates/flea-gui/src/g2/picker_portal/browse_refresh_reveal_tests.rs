//! The refresh follows the held highlight and respects subsequent manual scrolling.
use super::*;
use crate::g2::quick_look_overlay::scroller::overlay::Owner;
use gpui::MouseButton;

fn begin(f: &mut Fixture, text: &str) {
    f.update(|picker, cx| picker.find_begin(cx));
    edit(f, text);
}

pub(super) fn visible(f: &mut Fixture) -> bool {
    draw(f);
    f.update(|picker, cx| {
        picker
            .browse
            .listing
            .read(cx)
            .visible_cursor_offset()
            .is_some()
    })
}

fn clear_after_highlight_moved(cx: &mut TestAppContext, clear: &str, located_first: bool) {
    let mut names = files();
    names[43] = "z.txt".into();
    let mut f = ready(cx, &names);
    begin(&mut f, "z");
    changed(&mut f);
    if located_first {
        snapshot(&mut f, &names, 2);
        located(&mut f, "file-00.txt", 0);
        assert_eq!(f.read(|picker| picker.listing.state), "loading");
    }
    filter(
        &mut f,
        r#"{"t":"filtered","id":1,"query":"z","n":44,"rows":[43],"listing":1}"#,
    );
    assert_eq!(f.read(|picker| picker.listing.cursor), 43);
    keys(&mut f, clear);
    assert!(visible(&mut f));
    if !located_first {
        snapshot(&mut f, &names, 2);
        locate_requested_row(&mut f, &names);
    } else if !f.read(|picker| picker.browse.route.leaf.is_empty()) {
        locate_requested_row(&mut f, &names);
    }
    assert_eq!(f.read(|picker| picker.listing.state), "ready");
    assert_eq!(f.read(|picker| picker.listing.cursor), 43);
    assert!(visible(&mut f));
    assert!(f.checks.sent().is_empty());
}

#[gpui::test]
fn r8_escape_keeps_the_held_highlight_after_refresh(cx: &mut TestAppContext) {
    clear_after_highlight_moved(cx, "escape", false);
}

#[gpui::test]
fn r8_backspace_keeps_the_held_highlight_after_the_old_locate(cx: &mut TestAppContext) {
    clear_after_highlight_moved(cx, "backspace", true);
}

fn drag_scrollbar_to_top(f: &mut Fixture) {
    drag_scrollbar(f, false);
}

fn drag_scrollbar(f: &mut Fixture, bottom: bool) {
    let lane = f.update(|picker, cx| {
        picker.browse.listing.update(cx, |view, _| {
            view.overlay()
                .vertical_lane()
                .expect("scrollbar lane")
                .bounds
        })
    });
    f.cx.simulate_mouse_move(lane.center(), None, Modifiers::none());
    draw(f);
    let bar = f.update(|picker, cx| {
        picker.browse.listing.update(cx, |view, _| {
            view.overlay().painted_lane().expect("visible scrollbar")
        })
    });
    let from = bar.knob.center();
    let to = point(
        from.x,
        if bottom {
            bar.lane.bottom() - px(1.)
        } else {
            bar.lane.top() + px(1.)
        },
    );
    f.cx.simulate_mouse_move(from, None, Modifiers::none());
    f.cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    f.cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    f.cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    f.cx.run_until_parked();
}

fn move_then_scroll(cx: &mut TestAppContext, grid: bool, clear: bool, drag: bool) {
    let mut names = files();
    names.extend((0..84).map(|i| format!("other-{i:02}.txt")));
    let mut f = ready(cx, &names);
    let step = if grid {
        f.cx.simulate_resize(gpui::size(px(650.), px(650.)));
        keys(&mut f, "ctrl-3");
        draw(&mut f);
        let columns = f.update(|picker, cx| {
            let view = picker.browse.listing.read(cx);
            assert_eq!(view.view_mode(), "grid");
            view.grid_view()
                .layout(crate::grid::Shown::All(names.len()))
                .columns
        });
        assert!(columns > 1);
        columns
    } else {
        1
    };
    f.update(|picker, cx| picker.move_cursor(40, cx));
    if clear {
        begin(&mut f, "4");
        assert_eq!(f.read(|picker| picker.find.owner.query().to_owned()), "4");
        filter(
            &mut f,
            r#"{"t":"filtered","id":1,"query":"4","n":128,"rows":[40,41,42,43],"listing":1}"#,
        );
        assert_eq!(f.read(|picker| picker.listing.shown_total), 4);
    }
    changed(&mut f);
    if clear {
        keys(&mut f, "escape");
        assert!(f.read(|picker| picker.find.owner.query().is_empty()));
        assert_eq!(f.read(|picker| picker.listing.cursor), 40);
    }
    keys(&mut f, "down");
    let target = 40 + step;
    assert_eq!(f.read(|picker| picker.listing.cursor), target);
    assert!(visible(&mut f));
    assert!(scroll(&mut f) > 0.);
    if drag {
        drag_scrollbar_to_top(&mut f);
    } else {
        for _ in 0..100 {
            notch(&mut f, 5., false);
        }
    }
    assert_eq!(scroll(&mut f), 0.);
    snapshot(&mut f, &names, 2);
    located(&mut f, &names[target], target as i64);
    assert_eq!(f.read(|picker| picker.listing.state), "ready");
    assert_eq!(f.read(|picker| picker.listing.cursor), target);
    assert!(!visible(&mut f));
    assert_eq!(scroll(&mut f), 0.);
}

#[gpui::test]
fn r8_list_wheel_after_refresh_move_keeps_its_scroll(cx: &mut TestAppContext) {
    move_then_scroll(cx, false, false, false);
}

#[gpui::test]
fn r8_grid_scrollbar_after_refresh_move_keeps_its_scroll(cx: &mut TestAppContext) {
    move_then_scroll(cx, true, false, true);
}

#[gpui::test]
fn r8_list_scrollbar_after_clear_and_down_keeps_its_scroll(cx: &mut TestAppContext) {
    move_then_scroll(cx, false, true, true);
}

#[gpui::test]
fn r8_grid_wheel_after_clear_and_down_keeps_its_scroll(cx: &mut TestAppContext) {
    move_then_scroll(cx, true, true, false);
}

fn filter_reveal(cx: &mut TestAppContext, grid: bool, held_answer: bool, manual: bool) {
    let names: Vec<_> = (0..200)
        .map(|i| format!("{}-{i:03}.txt", if i < 60 { "a" } else { "z" }))
        .collect();
    let matches: Vec<_> = (0..60).collect();
    let mut f = ready(cx, &names);
    if grid {
        set_grid(&mut f);
    }
    f.update(|picker, cx| picker.move_cursor(150, cx));
    assert!(visible(&mut f));
    if held_answer {
        begin(&mut f, "a");
        changed(&mut f);
    } else {
        changed(&mut f);
        begin(&mut f, "a");
    }
    if manual {
        let before = scroll(&mut f);
        notch(&mut f, 3., false);
        assert_ne!(scroll(&mut f), before);
    }
    if held_answer {
        filter(
            &mut f,
            &format!(
                r#"{{"t":"filtered","id":1,"query":"a","n":200,"rows":{matches:?},"listing":1}}"#
            ),
        );
        assert_eq!(f.read(|picker| picker.listing.cursor), 0);
        assert_eq!(visible(&mut f), !manual);
    }
    snapshot(&mut f, &names, 2);
    locate_requested_row(&mut f, &names);
    let id = asked_filter(&f);
    filter(
        &mut f,
        &format!(
            r#"{{"t":"filtered","id":{id},"query":"a","n":200,"rows":{matches:?},"listing":2}}"#
        ),
    );
    assert_eq!(f.read(|picker| picker.listing.state), "ready");
    assert_eq!(f.read(|picker| picker.listing.cursor), 0);
    assert_eq!(visible(&mut f), !manual);
}

#[gpui::test]
fn r8_edited_filter_reveals_the_first_list_match_unless_scrolled(cx: &mut TestAppContext) {
    filter_reveal(cx, false, false, true);
    filter_reveal(cx, false, false, false);
}

#[gpui::test]
fn r8_edited_filter_reveals_the_first_grid_match_unless_scrolled(cx: &mut TestAppContext) {
    filter_reveal(cx, true, false, true);
    filter_reveal(cx, true, false, false);
}

#[gpui::test]
fn r8_held_filter_answer_reveals_the_list_match_unless_scrolled(cx: &mut TestAppContext) {
    filter_reveal(cx, false, true, true);
    filter_reveal(cx, false, true, false);
}

#[gpui::test]
fn r8_held_filter_answer_reveals_the_grid_match_unless_scrolled(cx: &mut TestAppContext) {
    filter_reveal(cx, true, true, true);
    filter_reveal(cx, true, true, false);
}

#[path = "browse_refresh_viewport_tests.rs"]
mod viewport;
