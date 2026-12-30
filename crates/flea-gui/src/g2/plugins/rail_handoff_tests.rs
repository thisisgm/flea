//! A remote plugin row's mount lands late: what the user did meanwhile decides the folder and the keyboard.
use super::{rail_activation_tests::*, rail_place_fixture::*};
use crate::{
    state::Shell,
    window::{dispatch::test_shell::land, navigate::Step},
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::rc::Rc;

pub(super) const ROW: &str = "Example Files";

/// An active production-wired window whose one plugin row is an unmounted remote folder.
pub(super) fn remote(
    cx: &mut TestAppContext,
) -> (Fixture, Entity<Shell>, Rc<Mounts>, VisualTestContext) {
    let (mut fixture, shell, mut cx) = Fixture::open("virtual-place", cx);
    let mounts = Rc::new(Mounts::default());
    cx.update(|window, cx| {
        window.activate_window();
        shell.update(cx, |s, cx| {
            s.subscribe_activation(window, cx);
            let join = s.rail.as_mut().unwrap();
            join.network = None;
            join.network_runner = mounts.clone();
        })
    });
    opens(&mut fixture, "sftp://fixture/share", &mut cx);
    (fixture, shell, mounts, cx)
}

pub(super) fn finish(mounts: &Mounts, cx: &mut VisualTestContext) {
    mounts.answer("mount", "", cx);
    mounts.answer("info", &format!("local path: {REMOTE}\n"), cx);
    frame(cx);
}

pub(super) fn step(shell: &Entity<Shell>, step: Step, cx: &mut VisualTestContext) {
    navigate(shell, step, cx);
    frame(cx);
}

#[gpui::test]
fn plugin_rail_late_mount_yields_to_a_built_in_row_clicked_meanwhile(cx: &mut TestAppContext) {
    let (_fixture, shell, mounts, mut cx) = remote(cx);
    add_built_in(&shell, &mut cx);
    press_key(&shell, ROW, "enter", &mut cx);
    click(&shell, "Built in", &mut cx);
    assert_eq!(place(&shell, 0, &mut cx), PHOTOS, "the click opens its row");
    assert!(on_rail(&shell, &mut cx), "a click moves no keyboard");
    finish(&mounts, &mut cx);
    assert_eq!(place(&shell, 0, &mut cx), PHOTOS, "the newer open stands");
    assert!(on_rail(&shell, &mut cx), "the late mount takes no keyboard");
}

/// A click on the folder already shown asks for no listing, so the mount still opens but the keyboard is the pointer's.
#[gpui::test]
fn plugin_rail_late_mount_leaves_the_keyboard_after_a_click_on_the_open_folder(
    cx: &mut TestAppContext,
) {
    let (_fixture, shell, mounts, mut cx) = remote(cx);
    step(&shell, Step::OpenPlace(PHOTOS.into()), &mut cx);
    let listing = shell.read_with(&cx, |s, _| {
        s.panes[0].as_ref().unwrap().pane.greatest_listing + 1
    });
    land(&shell, &mut cx, PHOTOS, Vec::new(), listing);
    add_built_in(&shell, &mut cx);
    press_key(&shell, ROW, "enter", &mut cx);
    click(&shell, "Built in", &mut cx);
    finish(&mounts, &mut cx);
    assert_eq!(place(&shell, 0, &mut cx), REMOTE);
    assert!(on_rail(&shell, &mut cx));
}

#[gpui::test]
fn plugin_rail_late_mount_never_opens_in_the_tab_switched_to(cx: &mut TestAppContext) {
    // The second tab shows another folder, then the same one, where only the tab tells them apart.
    for other in ["/files/beta", "/files"] {
        let (_fixture, shell, mounts, mut cx) = remote(cx);
        cx.update(|window, cx| {
            shell.update(cx, |s, cx| s.open_tab(0, other.into(), window, cx));
        });
        let listing = shell.read_with(&cx, |s, _| {
            s.panes[0].as_ref().unwrap().pane.greatest_listing + 1
        });
        if other != "/files" {
            land(&shell, &mut cx, other, Vec::new(), listing);
        }
        frame(&mut cx);
        let tab = |cx: &mut VisualTestContext| shell.read_with(cx, |s, _| s.active_tab_identity(0));
        press_key(&shell, ROW, "enter", &mut cx);
        let asked = tab(&mut cx);
        cx.simulate_keystrokes("ctrl-pagedown");
        frame(&mut cx);
        let shown = tab(&mut cx);
        assert!(shown.is_some() && shown != asked, "the other tab is shown");
        assert_eq!(place(&shell, 0, &mut cx), "/files");
        assert!(on_rail(&shell, &mut cx), "the rail keeps the keyboard");
        finish(&mounts, &mut cx);
        assert_eq!(tab(&mut cx), shown);
        assert_eq!(place(&shell, 0, &mut cx), "/files", "from {other}");
        assert!(on_rail(&shell, &mut cx), "from {other}");
    }
}

#[gpui::test]
fn plugin_rail_late_mount_still_lands_after_the_folder_is_read_again(cx: &mut TestAppContext) {
    let (_fixture, shell, mounts, mut cx) = remote(cx);
    press_key(&shell, ROW, "enter", &mut cx);
    let asked = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, _| s.panes[0].as_ref().unwrap().pane.list_requests)
    };
    let before = asked(&mut cx);
    step(&shell, Step::Refresh(None), &mut cx);
    assert_eq!(asked(&mut cx), before + 1, "the folder was listed again");
    finish(&mounts, &mut cx);
    assert_eq!(place(&shell, 0, &mut cx), REMOTE);
    assert!(!on_rail(&shell, &mut cx));
}

#[gpui::test]
fn plugin_rail_late_mount_opens_while_the_user_walks_the_rail(cx: &mut TestAppContext) {
    let (_fixture, shell, mounts, mut cx) = remote(cx);
    press_key(&shell, ROW, "enter", &mut cx);
    cx.simulate_keystrokes("up");
    frame(&mut cx);
    finish(&mounts, &mut cx);
    assert_eq!(place(&shell, 0, &mut cx), REMOTE);
    assert!(on_rail(&shell, &mut cx));
}

#[gpui::test]
fn plugin_rail_mount_landing_behind_another_window_moves_no_keyboard(cx: &mut TestAppContext) {
    for returns_first in [false, true] {
        let (_fixture, shell, mounts, mut cx) = remote(cx);
        press_key(&shell, ROW, "enter", &mut cx);
        assert!(cx.update(|window, _| window.is_window_active()));
        cx.deactivate_window();
        assert!(!cx.update(|window, _| window.is_window_active()));
        if returns_first {
            cx.update(|window, _| window.activate_window());
            cx.run_until_parked();
        }
        finish(&mounts, &mut cx);
        assert_eq!(place(&shell, 0, &mut cx), REMOTE, "the mount still opens");
        assert!(on_rail(&shell, &mut cx), "returns_first={returns_first}");
        cx.update(|window, _| window.activate_window());
        frame(&mut cx);
        assert!(on_rail(&shell, &mut cx), "nor does coming back move it");
    }
}

#[gpui::test]
fn plugin_rail_focus_that_left_and_returned_keeps_the_keyboard(cx: &mut TestAppContext) {
    for (leave, back) in [("tab", "shift-tab"), ("shift-tab", "tab")] {
        let (_fixture, shell, mounts, mut cx) = remote(cx);
        press_key(&shell, ROW, "enter", &mut cx);
        cx.simulate_keystrokes(leave);
        frame(&mut cx);
        // A header or list stop may hold the keyboard here, so only the rail's own focus is read.
        let held =
            cx.update(|window, cx| shell.read(cx).dual_focus.rail.contains_focused(window, cx));
        assert!(!held, "{leave} leaves the rail");
        cx.simulate_keystrokes(back);
        frame(&mut cx);
        assert!(on_rail(&shell, &mut cx), "{back} returns to it");
        finish(&mounts, &mut cx);
        assert_eq!(place(&shell, 0, &mut cx), REMOTE, "the mount still opens");
        assert!(on_rail(&shell, &mut cx), "{leave} then {back}");
    }
}
