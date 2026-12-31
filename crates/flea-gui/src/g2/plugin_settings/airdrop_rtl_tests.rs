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

    // 2. Driven RTL stacked AirDrop (ar + layout_mirrored): narrow containment + unclamped anchor & pick.
    for (pane_w, expect_unclamped) in [(302., false), (380., true)] {
        let (pane, _, mut cx) = open_airdrop(
            &mut app,
            AirDropCase {
                theme: "tokyo-night",
                locale: "ar",
                base: 20,
                width: pane_w,
                enabled: true,
                rtl: true,
            },
            ready(),
        );
        let picked: Rc<std::cell::RefCell<Option<(&'static str, String)>>> =
            Rc::new(std::cell::RefCell::new(None));
        let picked_ref = picked.clone();
        let sub = cx.update(|_, cx| {
            cx.subscribe(&pane, move |_, effect: &Effect, _| {
                if let Effect::AirdropReceiving(mode, folder) = effect {
                    *picked_ref.borrow_mut() = Some((*mode, folder.clone()));
                }
            })
        });
        let (rec_bounds, val_bounds, trig_bounds) = pane.read_with(&cx, |pane, _| {
            let idx = pane
                .page()
                .rows()
                .iter()
                .position(|r| r.id() == RECEIVING_ID)
                .expect("Receiving row");
            (
                pane.probe.bounds(&format!("row:{RECEIVING_ID}")).unwrap(),
                pane.probe
                    .bounds(&format!("value:{idx}"))
                    .expect("stacked RTL value probe"),
                pane.probe.bounds(&format!("trigger:{idx}")).unwrap(),
            )
        });
        assert!(
            val_bounds.left() >= rec_bounds.left()
                && val_bounds.right() <= rec_bounds.right()
                && val_bounds.size.width > px(0.)
                && val_bounds.size.height > px(0.),
            "RTL stacked value stays inside row ({val_bounds:?} in {rec_bounds:?})"
        );
        assert!(
            trig_bounds.left() >= rec_bounds.left()
                && trig_bounds.right() <= rec_bounds.right()
                && trig_bounds.center().x > rec_bounds.center().x + px(40.),
            "RTL trigger must sit asymmetrically on trailing side ({trig_bounds:?} in {rec_bounds:?})"
        );
        // Click the mirrored trigger on the left side (strictly asymmetric from row center).
        let mirrored_trigger =
            gpui::point(px(pane_w) - trig_bounds.center().x, trig_bounds.center().y);
        assert!(
            mirrored_trigger.x < rec_bounds.center().x - px(40.),
            "mirrored trigger click must be asymmetric ({mirrored_trigger:?} vs {rec_bounds:?})"
        );
        cx.simulate_click(mirrored_trigger, Modifiers::none());
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx));
        let rtl_frame = pane
            .read_with(&cx, |pane, _| pane.menu_frame())
            .expect("asymmetric click on mirrored RTL trigger opens dropdown");
        assert!(
            rtl_frame.x >= 0. && rtl_frame.x + rtl_frame.w <= pane_w + 0.5,
            "RTL dropdown stays inside viewport at {pane_w}: {rtl_frame:?}"
        );
        if expect_unclamped {
            assert!(
                rtl_frame.x > 10.,
                "expected unclamped RTL dropdown at {pane_w}, got {rtl_frame:?}"
            );
            assert!(
                (rtl_frame.x + rtl_frame.w - f32::from(trig_bounds.right())).abs() <= 1.5,
                "RTL dropdown anchor right edge {rtl_frame:?} must match trigger right {:?}",
                trig_bounds.right()
            );
        }
        let (labels, cursor) = pane
            .read_with(&cx, |pane, _| pane.menu_state())
            .expect("RTL menu state");
        assert_eq!(labels.len(), 3, "Receiving has 3 options");
        assert_eq!(cursor, Some(0), "initial selected option is Off (index 0)");
        if expect_unclamped {
            cx.simulate_keystrokes("down enter");
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx));
            assert!(pane.read_with(&cx, |pane, _| pane.menu_state()).is_none());
            assert_eq!(
                *picked.borrow(),
                Some(("everyone", "/home/u/Downloads".into())),
                "RTL menu selection must emit exact selected option and folder"
            );
        } else {
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            assert!(pane.read_with(&cx, |pane, _| pane.menu_state()).is_none());
        }
        drop(sub);
        cx.update(|window, _| window.remove_window());
    }
}
