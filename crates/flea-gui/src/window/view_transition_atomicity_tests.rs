//! Layer 4 `view-transition` gate: changing what a pane shows never moves, resizes or covers the window's own bars.
use crate::{list::Metrics, window::startup::View};
use gpui::TestAppContext;

#[path = "view_transition/cover_late.rs"]
mod cover_late;
#[path = "view_transition/cover_work.rs"]
mod cover_work;
#[path = "view_transition/covers.rs"]
mod covers;
#[path = "view_transition/layers.rs"]
mod layers;
#[path = "view_transition/menu_keys.rs"]
mod menu_keys;
#[path = "view_transition/narrow.rs"]
mod narrow;
#[path = "view_transition/overlays.rs"]
mod overlays;
#[path = "view_transition/rig.rs"]
mod rig;
#[path = "view_transition/rows.rs"]
mod rows;
#[path = "view_transition/trash_count.rs"]
mod trash_count;

use rig::{Place, Rig, Sidebar, PLACES, SIDEBARS, SIZES};

/// Folder to a place and back leaves every bar on the same pixels, laid and painted.
fn assert_chrome_invariant(rig: &mut Rig, place: Place, side: usize, at: &str) {
    // In Dual the tab strip belongs to the focused pane, so both frames compare under the same focus.
    rig.focus(side);
    let before = rig.bars();
    let bar = rig.edit(|shell, _, _| Metrics::for_typeface(&shell.active_typeface()).chrome);
    assert_eq!(before.laid[0][3], bar, "{at}: the toolbar's height");
    rig.enter(place, side);
    assert_eq!(rig.bars(), before, "{at}: folder to {place:?}");
    rig.leave(place, side);
    rig.focus(side);
    assert_eq!(rig.bars(), before, "{at}: {place:?} back to the folder");
}

fn overlap(a: [f32; 4], b: [f32; 4]) -> f32 {
    let span = |at: usize| (a[at] + a[at + 2]).min(b[at] + b[at + 2]) - a[at].max(b[at]);
    span(0).max(0.) * span(1).max(0.)
}

/// No two bars and no bar and pane share a pixel, and together they fill the window's height.
fn assert_disjoint_chrome(rig: &mut Rig, sidebar: Sidebar, at: &str) {
    let geometry = rig.geometry();
    let dual = rig.edit(|shell, _, _| shell.view == View::Dual);
    let rect = |r: &crate::window::composition::Rect| [r.x, r.y, r.width, r.height];
    let mut parts = vec![
        ("chrome", rect(&geometry.chrome)),
        ("tabs", rect(&geometry.tabs)),
        ("status", rect(&geometry.status)),
        ("pane 0", rect(&geometry.panes[0])),
    ];
    if dual {
        parts.push(("pane 1", rect(&geometry.panes[1])));
    }
    if sidebar == Sidebar::Docked && !geometry.rail_overlay {
        parts.push(("rail", rect(&geometry.rail)));
    }
    for (index, (name, a)) in parts.iter().enumerate() {
        for (other, b) in &parts[index + 1..] {
            assert_eq!(overlap(*a, *b), 0., "{at}: {name} {a:?} over {other} {b:?}");
        }
    }
    let pane = geometry.panes[0];
    assert_eq!(pane.y, geometry.tabs.y + geometry.tabs.height, "{at}");
    assert_eq!(pane.y + pane.height, geometry.status.y, "{at}");
}

/// Every place at every text size, sidebar and tab count of one window size.
fn walk(cx: &mut TestAppContext, window: (f32, f32), views: &[View]) {
    let mut rig = Rig::new(cx, window);
    for tabs in [1, 2] {
        if tabs == 2 {
            rig.act("tabNew");
        }
        for sidebar in SIDEBARS {
            rig.sidebar(sidebar);
            for text in 9..=20 {
                rig.text(text);
                let view = views[text as usize % views.len()];
                rig.view(view);
                for place in PLACES {
                    let side = usize::from(view == View::Dual);
                    let at = format!("{window:?} text {text} {sidebar:?} {tabs} tabs {view:?}");
                    assert_chrome_invariant(&mut rig, place, side, &at);
                    assert_disjoint_chrome(&mut rig, sidebar, &at);
                }
            }
        }
    }
    rig.done();
}

#[gpui::test]
fn chrome_is_invariant_in_every_place_at_560(cx: &mut TestAppContext) {
    walk(cx, SIZES[0], &[View::List, View::Columns, View::Grid]);
}

#[gpui::test]
fn chrome_is_invariant_in_every_place_at_900(cx: &mut TestAppContext) {
    walk(cx, SIZES[1], &[View::List, View::Columns, View::Grid]);
}

#[gpui::test]
fn chrome_is_invariant_in_every_place_at_1280(cx: &mut TestAppContext) {
    walk(
        cx,
        SIZES[2],
        &[View::List, View::Dual, View::Columns, View::Grid],
    );
}

#[gpui::test]
fn chrome_is_invariant_in_every_place_at_1920(cx: &mut TestAppContext) {
    walk(cx, SIZES[3], &[View::List, View::Dual]);
}

/// Negative control 1: List to Trash with one tab.
#[gpui::test]
fn control_01_trash_keeps_the_toolbar(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, SIZES[2]);
    rig.text(14);
    assert_chrome_invariant(&mut rig, Place::Trash, 0, "1280x800 text 14, 1 tab");
    rig.done();
}

/// Negative control 2: List to Trash with two tabs.
#[gpui::test]
fn control_02_trash_keeps_the_toolbar_and_the_tab_strip(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, SIZES[2]);
    rig.text(14);
    rig.act("tabNew");
    assert_eq!(rig.geometry().rail.y, 60.);
    assert_chrome_invariant(&mut rig, Place::Trash, 0, "1280x800 text 14, 2 tabs");
    rig.done();
}

/// Negative control 3: List to Flash with two tabs.
#[gpui::test]
fn control_03_flash_keeps_the_toolbar_and_the_tab_strip(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, SIZES[2]);
    rig.text(14);
    rig.act("tabNew");
    assert_eq!(rig.geometry().rail.y, 60.);
    assert_chrome_invariant(&mut rig, Place::Flash, 0, "1280x800 text 14, 2 tabs");
    rig.done();
}
