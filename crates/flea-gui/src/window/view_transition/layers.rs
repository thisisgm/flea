//! What stands above what: the revealed sidebar over a pane's cover, a tab's cover gone with its tab, a strip in its own pane.
use super::rig::{Place, Rig, Sidebar, SIZES};
use crate::{
    list::Metrics,
    window::{
        startup::View,
        u07_tests::{press, read},
    },
};
use flea::ui_logic_rail_places::{
    order::{Heading, RailSection},
    rail::RailEntry,
};
use gpui::{point, px, Modifiers, TestAppContext};

/// The pointer rests on the window's left edge past the dwell, which opens the auto-hide sidebar.
fn reveal(rig: &mut Rig) {
    let edge = point(px(crate::rail::geometry::EDGE / 2.), px(100.));
    rig.cx.simulate_mouse_move(edge, None, Modifiers::none());
    rig.cx.run_until_parked();
    let dwell = std::time::Duration::from_millis(crate::rail::DWELL_MS);
    rig.cx.advance_clock(dwell);
    rig.draw();
}

/// Negative control 4: the revealed sidebar stands over Flash and takes the press on its own row.
#[gpui::test]
fn control_04_the_revealed_sidebar_stands_over_a_cover(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, SIZES[0]);
    rig.sidebar(Sidebar::Overlay);
    rig.edit(|shell, _, cx| {
        let home = RailEntry {
            label: "Home".into(),
            path: "/home".into(),
            glyph: "house",
            ..Default::default()
        };
        let places = shell.rail.as_ref().unwrap().places.clone();
        places.update(cx, |places, cx| {
            let heading = Heading::Key("places.heading.places");
            let rows = vec![home];
            places.replace_sections(vec![RailSection { heading, rows }], cx)
        });
    });
    reveal(&mut rig);
    let shell = rig.shell.clone();
    let row = read(&shell, &mut rig.cx, "railRowCentre", &["0"]);
    assert!(
        !row.is_empty(),
        "the revealed sidebar draws its first place"
    );
    rig.enter(Place::Flash, 0);
    // Where the place stands now: a cover that moves the sidebar is the chrome tests' finding, not this one's.
    let row = read(&shell, &mut rig.cx, "railRowCentre", &["0"]);
    press(&mut rig.cx, &row, 1);
    rig.draw();
    assert!(
        !rig.shows(Place::Flash, 0),
        "the press on the sidebar's place at {row} reached Flash under it"
    );
    rig.done();
}

/// Negative control 5: a tab's cover stays with the tab it was opened in.
#[gpui::test]
fn control_05_a_tab_switch_clears_the_cover(cx: &mut TestAppContext) {
    for place in [Place::Flash, Place::Trash] {
        for action in ["tabNext", "tabNew"] {
            let mut rig = Rig::new(cx, SIZES[2]);
            rig.act("tabNew");
            rig.enter(place, 0);
            let before = rig.bars();
            rig.act(action);
            assert!(!rig.shows(place, 0), "{place:?} after {action}");
            let after = rig.bars();
            assert_eq!(after.laid, before.laid, "{place:?} after {action}");
            rig.done();
        }
    }
}

/// The first pane's strip, its active column's top and height, and the heights its rows and its columns scroll in.
fn first_pane(rig: &mut Rig) -> [f32; 5] {
    let strip = rig.edit(|shell, _, _| shell.slots.strip_height_for(0));
    let shell = rig.shell.clone();
    let area = read(&shell, &mut rig.cx, "columnActiveRect", &[]);
    let area: Vec<f32> = area
        .split_whitespace()
        .map(|n| n.parse().unwrap())
        .collect();
    let [rows, tracks] = rig.edit(|shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        let columns = host.columns.as_ref().unwrap();
        [host.pane.viewport_height(), columns.area.height()]
    });
    [strip, area[1], area[3], rows, tracks]
}

/// Negative control 6: Filter or Jump on the second Dual pane leaves the first pane's height alone in every view.
#[gpui::test]
fn control_06_a_strip_belongs_to_its_own_pane(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, SIZES[2]);
    for text in 9..=20 {
        rig.text(text);
        rig.view(View::Columns);
        let alone = first_pane(&mut rig);
        assert_eq!(alone[0], 0., "text {text}");
        for place in [Place::Filter, Place::Jump] {
            rig.view(View::Dual);
            rig.enter(place, 1);
            rig.view(View::Columns);
            let kept = rig.edit(|shell, _, _| shell.slots.strip_height_for(1));
            assert!(kept > 0., "text {text}: {place:?} still stands on pane 1");
            assert_eq!(
                first_pane(&mut rig),
                alone,
                "text {text}: {place:?} on pane 1 moved pane 0"
            );
            rig.view(View::Dual);
            rig.leave(place, 1);
        }
    }
    rig.done();
}

/// The strip a pane does hold stands between its header and its rows, and all three stay inside the pane.
#[gpui::test]
fn a_panes_own_strip_header_and_rows_share_its_height(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, SIZES[2]);
    for text in 9..=20 {
        rig.text(text);
        for view in [View::List, View::Dual] {
            rig.view(view);
            for place in [Place::Filter, Place::Jump] {
                rig.enter(place, 0);
                let at = format!("text {text} {view:?} {place:?}");
                let pane = rig.geometry().panes[0];
                let strip = rig.edit(|shell, _, _| shell.slots.strip_height_for(0));
                let bar =
                    rig.edit(|shell, _, _| Metrics::for_typeface(&shell.active_typeface()).header);
                assert!(strip > 0., "{at}");
                let header = rig.painted("header-0").expect("the header is painted");
                assert_eq!(header[3], bar, "{at}: header");
                let mut top = pane.y;
                if view == View::Dual {
                    let path = rig.painted("path-0").expect("the path strip is painted");
                    assert_eq!([path[1], path[3]], [top, bar], "{at}: path");
                    top += bar;
                }
                assert_eq!(header[1], top, "{at}: the header follows the path strip");
                assert!(top + bar + strip < pane.y + pane.height, "{at}");
                rig.leave(place, 0);
            }
        }
    }
    rig.done();
}
