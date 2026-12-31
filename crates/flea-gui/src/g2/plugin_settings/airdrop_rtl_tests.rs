//! Driven click, keyboard, and RTL dropdown anchoring tests for narrow stacked AirDrop rows.
use super::super::seam::Effect;
use super::narrow::{app_with_mono, open_airdrop, ready, AirDropCase};
use flea::ui_logic_plugin_settings::airdrop::{FOLDER_ID, RECEIVING_ID};
use gpui::{px, Modifiers};
use std::{cell::Cell, rc::Rc};

#[test]
fn narrow_stacked_airdrop_driven_click_keyboard_and_rtl() {
    let mut app = app_with_mono();

    // 1. Driven enabled click + keyboard selection on narrow stacked LTR AirDrop.
    let (pane, _, mut cx) = open_airdrop(
        &mut app,
        AirDropCase {
            theme: "tokyo-night",
            locale: "en",
            base: 20,
            width: 302.,
            enabled: true,
            rtl: false,
        },
        ready(),
    );
    let rec_row = pane.read_with(&cx, |pane, _| {
        pane.probe
            .bounds(&format!("row:{RECEIVING_ID}"))
            .expect("Receiving row bounds")
    });
    let got_receiving = Rc::new(Cell::new(false));
    let got_folder = Rc::new(Cell::new(false));
    let recv_flag = got_receiving.clone();
    let folder_flag = got_folder.clone();
    let sub = cx.update(|_, cx| {
        cx.subscribe(&pane, move |_, effect: &Effect, _| match effect {
            Effect::AirdropReceiving(..) => recv_flag.set(true),
            Effect::AirdropFolder(_) => folder_flag.set(true),
            _ => {}
        })
    });
    cx.simulate_click(rec_row.center(), Modifiers::none());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx));
    let menu_frame = pane
        .read_with(&cx, |pane, _| pane.menu_frame())
        .expect("clicking stacked Receiving opens dropdown menu");
    assert!(
        menu_frame.x >= 0. && menu_frame.x + menu_frame.w <= 302.5,
        "LTR narrow dropdown must fit inside viewport: {menu_frame:?}"
    );
    cx.simulate_keystrokes("down enter");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx));
    assert!(
        pane.read_with(&cx, |pane, _| pane.menu_state()).is_none(),
        "Enter picks option and closes dropdown"
    );
    assert!(
        got_receiving.get(),
        "picking from narrow stacked Receiving dropdown must emit Effect::AirdropReceiving"
    );
    let folder_row = pane.read_with(&cx, |pane, _| {
        pane.probe
            .bounds(&format!("row:{FOLDER_ID}"))
            .expect("folder row bounds")
    });
    cx.simulate_click(folder_row.center(), Modifiers::none());
    cx.run_until_parked();
    drop(sub);
    assert!(
        got_folder.get(),
        "clicking narrow stacked folder row must emit Effect::AirdropFolder"
    );
    cx.update(|window, _| window.remove_window());

    // 2. Driven RTL narrow stacked AirDrop (ar + layout_mirrored): mirrored placement + dropdown anchoring.
    let (pane, _, mut cx) = open_airdrop(
        &mut app,
        AirDropCase {
            theme: "tokyo-night",
            locale: "ar",
            base: 20,
            width: 302.,
            enabled: true,
            rtl: true,
        },
        ready(),
    );
    let (rec_bounds, trig_bounds) = pane.read_with(&cx, |pane, _| {
        let idx = pane
            .page()
            .rows()
            .iter()
            .position(|r| r.id() == RECEIVING_ID)
            .expect("Receiving row");
        (
            pane.probe.bounds(&format!("row:{RECEIVING_ID}")).unwrap(),
            pane.probe.bounds(&format!("trigger:{idx}")).unwrap(),
        )
    });
    assert!(
        trig_bounds.left() >= rec_bounds.left() && trig_bounds.right() <= rec_bounds.right(),
        "RTL trigger stays inside stacked row ({trig_bounds:?} in {rec_bounds:?})"
    );
    let visual_center = gpui::point(px(302.) - rec_bounds.center().x, rec_bounds.center().y);
    cx.simulate_click(visual_center, Modifiers::none());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx));
    let rtl_frame = pane
        .read_with(&cx, |pane, _| pane.menu_frame())
        .expect("clicking RTL stacked Receiving opens dropdown");
    assert!(
        rtl_frame.x >= 0. && rtl_frame.x + rtl_frame.w <= 302.5,
        "RTL dropdown stays anchored inside viewport: {rtl_frame:?}"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(pane.read_with(&cx, |pane, _| pane.menu_state()).is_none());
    cx.update(|window, _| window.remove_window());
}
