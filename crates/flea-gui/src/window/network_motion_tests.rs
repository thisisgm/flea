//! The network cards open and close on the first frame.
use super::*;
use crate::window::dispatch::test_shell::{land, open_root};

fn top(cx: &mut VisualTestContext, name: &'static str) -> f32 {
    f32::from(
        cx.debug_bounds(name)
            .unwrap_or_else(|| panic!("{name} is drawn"))
            .origin
            .y,
    )
}

#[gpui::test]
fn pb_network_2_network_card_snaps_open_and_closed(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", Vec::new(), 1);
    cx.update(|_, cx| cx.set_reduce_motion(false));
    cx.simulate_keystrokes("a");
    frame(&mut cx);
    let first = top(&mut cx, "network-motion");
    frame(&mut cx);
    assert_eq!(top(&mut cx, "network-motion"), first);
    cx.simulate_keystrokes("escape");
    frame(&mut cx);
    assert!(
        cx.debug_bounds("network-motion").is_none(),
        "close retires on frame one"
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn pb_network_2_share_browser_snaps_open_and_closed(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", Vec::new(), 1);
    cx.update(|_, cx| cx.set_reduce_motion(false));
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let origin = shell.network_origin(0);
            shell.network_service(
                &Effect::Shares {
                    uri: "smb://nas/".into(),
                    label: "NAS".into(),
                    names: vec!["Docs".into()],
                    origin,
                },
                window,
                cx,
            );
        })
    });
    frame(&mut cx);
    let first = top(&mut cx, "share-motion");
    frame(&mut cx);
    assert_eq!(top(&mut cx, "share-motion"), first);
    cx.simulate_keystrokes("escape");
    frame(&mut cx);
    assert!(
        cx.debug_bounds("share-motion").is_none(),
        "close retires on frame one"
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

// EY-397: WindowBody.qml placed the ShareBrowser over the owner's listSlot, so the list header stays drawn above the shares.
#[gpui::test]
fn ey397_share_browser_covers_the_listing_and_keeps_the_header(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", Vec::new(), 1);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let origin = shell.network_origin(0);
            shell.network_service(
                &Effect::Shares {
                    uri: "smb://nas/".into(),
                    label: "NAS".into(),
                    names: vec!["flea".into(), "secret".into()],
                    origin,
                },
                window,
                cx,
            );
        })
    });
    frame(&mut cx);
    cx.advance_clock(Duration::from_millis(400));
    frame(&mut cx);
    let shares = cx
        .debug_bounds("share-motion")
        .expect("the browser is drawn");
    let (pane, header) = cx.update(|window, cx| {
        let shell = shell.read(cx);
        let host = shell.panes[0].as_ref().unwrap();
        let header = crate::list::Metrics::for_typeface(&host.list.borrow().typeface).header;
        (shell.geometry(window).panes[0], header)
    });
    let top = f32::from(shares.origin.y);
    assert!(
        (top - (pane.y + header)).abs() < 0.5,
        "the shares start under the list header: {top} vs {} + {header}",
        pane.y
    );
    assert!((f32::from(shares.size.width) - pane.width).abs() < 0.5);
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
