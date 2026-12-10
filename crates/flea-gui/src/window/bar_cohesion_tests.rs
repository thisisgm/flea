//! Outer 30 px toolbar and status bar cohesion with 27 px list header and docked rail alignment.
use crate::{
    list::{Metrics, Typeface},
    path::{chrome::Sizes, field, scale::Scale, suggestions::Popup},
    rail::geometry::DEFAULT_WIDTH,
    window::{
        composition::Geometry,
        dispatch::test_shell::{land, open_root},
        startup::{Settings, View},
        u07_tests::read,
    },
};
use flea::{jsondoc::Json, protocol::RowFacts};
use gpui::{point, px, size, Bounds, TestAppContext};

#[test]
fn bar_cohesion_metrics_separate_outer_chrome_from_list_header() {
    let default = Metrics::at(px(14.));
    assert_eq!(default.chrome, 30.);
    assert_eq!(default.header, 27.);
    for (base, chrome, header, inner) in [
        (10, 21., 19., 21.),
        (12, 26., 23., 26.),
        (14, 30., 27., 30.),
        (15, 32., 30., 31.),
        (16, 34., 31., 34.),
        (18, 39., 35., 39.),
        (20, 43., 37., 43.),
    ] {
        let face = Typeface::omarchy_default().at_base(base);
        let metrics = Metrics::for_typeface(&face);
        assert_eq!(
            (metrics.chrome, metrics.header),
            (chrome, header),
            "base {base}"
        );
        let sizes = Sizes::at(&face);
        assert_eq!(
            (sizes.band, sizes.inner()),
            (chrome, inner),
            "toolbar band and inner height at base {base}"
        );
    }
}

#[test]
fn bar_cohesion_geometry_frames_rail_and_panes_between_30px_bars() {
    let settings = Settings::from_json(Json::Null);
    let list = Geometry::measure(1100., 700., &settings, View::List, false);
    assert_eq!((list.chrome.y, list.chrome.height), (0., 30.));
    assert_eq!((list.status.y, list.status.height), (670., 30.));
    assert_eq!(list.header_height(), 27.);
    assert_eq!(
        (list.rail.y, list.rail.width, list.rail.height),
        (30., DEFAULT_WIDTH, 640.)
    );
    assert_eq!((list.panes[0].y, list.panes[0].height), (30., 640.));
    let list_rows = list.rows(0, false, 0.);
    assert_eq!((list_rows.y, list_rows.height), (57., 613.));
    assert_eq!(list.content_height_for(0, View::Grid, 0.), 640.);
    assert_eq!(list.content_height_for(0, View::Columns, 0.), 640.);

    let tabbed = Geometry::measure(1100., 700., &settings, View::List, true);
    assert_eq!((tabbed.tabs.y, tabbed.tabs.height), (30., 27.));
    assert_eq!((tabbed.rail.y, tabbed.rail.height), (57., 613.));
    assert_eq!((tabbed.panes[0].y, tabbed.panes[0].height), (57., 613.));
    assert_eq!(tabbed.rows(0, false, 0.).y, 84.);

    let dual = Geometry::measure(1100., 700., &settings, View::Dual, false);
    let dual_rows = dual.rows(0, true, 0.);
    assert_eq!((dual_rows.y, dual_rows.height), (84., 586.));
}

#[test]
fn bar_cohesion_path_controls_field_and_popup_anchor_to_30px_bar() {
    let face = Typeface::omarchy_default();
    let sizes = Sizes::at(&face);
    assert_eq!(
        (sizes.band, sizes.inner(), sizes.mark, sizes.ring),
        (30., 30., 16., 22.)
    );
    assert_eq!((sizes.inner() - sizes.mark) / 2., 7.);
    assert_eq!(((sizes.inner() - sizes.ring) / 2.).round(), 4.);

    let slot = Bounds::new(point(px(0.), px(0.)), size(px(400.), px(sizes.inner())));
    let field_box = field::frame(slot);
    assert_eq!(
        (f32::from(field_box.top()), f32::from(field_box.bottom())),
        (2., 28.)
    );
    assert_eq!(f32::from(field_box.center().y), 15.);

    let scale = Scale::at(&face);
    assert_eq!(scale.chrome, 30.);
    assert_eq!(scale.top(), 33.);
    let popup = Popup::measure(scale, 700., 60., 400., 50);
    assert_eq!(popup.y, 33.);
    assert!(popup.y + popup.height <= 700. - 30. - scale.clear + 0.001);
}

#[gpui::test]
fn bar_cohesion_mounted_shell_paints_30px_bars_27px_header_and_aligned_rail(
    cx: &mut TestAppContext,
) {
    let (shell, cx) = open_root(cx, "default");
    cx.simulate_resize(size(px(1100.), px(700.)));
    land(
        &shell,
        cx,
        "/files",
        vec![RowFacts {
            name: "alpha.txt".into(),
            ..Default::default()
        }],
        1,
    );
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();

    assert_eq!(read(&shell, cx, "chromeHeight", &[]), "30");
    cx.update(|window, cx| {
        let shell = shell.read(cx);
        let geometry = shell.geometry(window);
        assert_eq!((geometry.chrome.y, geometry.chrome.height), (0., 30.));
        assert_eq!((geometry.status.y, geometry.status.height), (670., 30.));
        assert_eq!(
            (geometry.rail.y, geometry.rail.width, geometry.rail.height),
            (30., DEFAULT_WIDTH, 640.)
        );
        assert_eq!(geometry.panes[0].y, geometry.rail.y);

        let list = shell.panes[0].as_ref().unwrap().list.borrow();
        let header = list.header.drawn.bounds;
        assert_eq!(
            (f32::from(header.origin.y), f32::from(header.size.height)),
            (30., 27.)
        );

        let footer = shell.surfaces[0].footer.as_ref().unwrap().read(cx);
        let status_frame = footer
            .painted
            .get("frame")
            .expect("status frame painted")
            .bounds;
        assert_eq!(
            (
                f32::from(status_frame.origin.y),
                f32::from(status_frame.size.height)
            ),
            (670., 30.)
        );

        let rail = shell.rail.as_ref().unwrap().places.read(cx);
        let laid = rail.laid.borrow();
        assert!(laid.painted);
        let places = laid.headers.first().expect("PLACES header painted");
        assert_eq!(
            places.rect.y, 44.,
            "PLACES keeps 14 px top pad under 30 px toolbar"
        );
        let first_row = laid.rows.first().expect("first rail row painted");
        assert_eq!(
            (first_row.rect.y, first_row.rect.height),
            (places.rect.y + places.rect.height, 29.)
        );
    });
}
