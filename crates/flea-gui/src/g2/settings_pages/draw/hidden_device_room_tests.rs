//! Verifies Row::HiddenDevice skips generic Room shaping and bounds 64-row Cartesian Places redraws.
use crate::g2::settings_pages::{draw::Line, panel::Panel, seams::Facts, view::SettingsView};
use crate::list::bench;
use flea::ui_logic_settings_pages::rows::Kind;
use gpui::{px, size};
use std::borrow::Cow;
use std::sync::Arc;

fn cartesian_64_places_json() -> String {
    let head = "A".repeat(20);
    let mid = "B".repeat(38);
    let tail = "C".repeat(67);
    let mut items = Vec::with_capacity(64);
    for side in ['X', 'Y'] {
        for n in 0..32usize {
            let name = format!("{head}{side}{mid}{n:02}{tail}");
            assert_eq!(name.len(), 128);
            items.push(format!(
                r#"{{"id":"partuuid:00000000-0000-0000-{side:04}-{n:012}","label":"{name}"}}"#
            ));
        }
    }
    format!(
        r#"{{"places":{{"rail":"shown","sidebarWidth":192,"showUnmounted":true,"hiddenDevices":[{}]}}}}"#,
        items.join(",")
    )
}

#[test]
fn hidden_device_skips_generic_room_shaping_and_bounds_cartesian_64_redraw() {
    let mut app = bench::real_cx();
    app.update(|cx| {
        cx.text_system()
            .add_fonts(vec![Cow::Borrowed(
                include_bytes!("../../../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice(),
            )])
            .unwrap();
    });
    let doc = flea::jsondoc::parse(&cartesian_64_places_json()).unwrap();
    let store = Box::new(crate::window::settings::SessionStore {
        document: doc,
        patches: std::rc::Rc::new(std::cell::RefCell::new(Vec::new())),
    });
    let mut panel = Panel::new(
        store,
        Facts::default(),
        Arc::new(crate::test_catalogs::english()),
    );
    panel.show_section("places");
    let (view, mut cx) = app.add_window_view(|window, cx| {
        window.activate_window();
        let mut view = SettingsView::new(panel, cx);
        view.typeface = bench::bench_typeface().at_base(20);
        view
    });
    cx.simulate_resize(size(px(560.), px(720.)));
    cx.update(|window, cx| window.draw(cx));

    // 1. Direct layout_line call on a HiddenDevice row must skip generic Room shaping completely.
    cx.update(|window, cx| {
        let view = view.read(cx);
        let (idx, row) = view
            .panel
            .rows
            .iter()
            .enumerate()
            .find(|(_, r)| r.kind == Kind::HiddenDevice)
            .expect("hidden device row");
        let mut line = Line::row(row, idx, false);
        view.layout_line(&mut line, view.panel.pane.0, window);
        assert!(
            line.room.is_none(),
            "layout_line must skip generic Room shaping for Kind::HiddenDevice"
        );
    });

    // 2. Full-frame Places redraw on the 64-row 128-byte Cartesian fixture runs 0 Room calls, 1 layout pass.
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.hidden_layout_passes.set(0);
            v.hidden_counters.set((0, 0));
            cx.notify();
        });
        window.refresh();
        window.draw(cx);
        let v = view.read(cx);
        assert_eq!(v.hidden_layout_passes.get(), 1);
        let (room_calls, shape_calls) = v.hidden_counters.get();
        println!("SHAPING_CARTESIAN_64_REDRAW room={room_calls} shape={shape_calls}");
        assert_eq!(
            room_calls, 0,
            "Places redraw must make 0 generic Room shaping calls for Kind::HiddenDevice"
        );
        assert!(
            shape_calls > 0 && shape_calls <= 1 + 64 * 36,
            "64-row Cartesian Places redraw used {shape_calls} shaping calls (expected 1..={})",
            1 + 64 * 36
        );
    });
    cx.update(|window, _| window.remove_window());
}
