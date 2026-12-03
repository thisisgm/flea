use super::{
    geometry::{self, BACKDROP, INNER, OUTER},
    glyphs,
    model::{ActionWheel, Mode, Target, WheelCapture, WheelChoice},
};
use std::f32::consts::{FRAC_PI_2, PI};

fn sample_target(name: &str, ext: &str) -> Target {
    Target {
        side: 0,
        path: Some(format!("/files/{name}")),
        ext: Some(ext.to_owned()),
        capture: WheelCapture::default(),
    }
}

#[test]
fn geometry_angles_sectors_and_gaps_match_tangerine() {
    assert!((geometry::angle_for(0, 7) - FRAC_PI_2).abs() < 1e-4);
    assert!((geometry::angle_for(1, 6) - (FRAC_PI_2 - PI / 3.0)).abs() < 1e-4);
    assert!((geometry::angle_for(0, 3) - PI).abs() < 1e-4);

    let radius = (INNER + OUTER) * 0.5;
    for i in 0..7 {
        let (x, y) = geometry::point_at(radius, geometry::angle_for(i, 7));
        assert_eq!(geometry::index_at(x, y, 7), Some(i), "petal {i}");
    }
    assert_eq!(geometry::index_at(0.0, 0.0, 7), None);
    assert_eq!(geometry::index_at(INNER - 1.0, 0.0, 7), None);
    assert_eq!(geometry::index_at(OUTER + 1.0, 0.0, 7), None);

    let boundary = geometry::angle_for(0, 6) - PI / 6.0;
    let (gx, gy) = geometry::point_at(radius, boundary);
    assert_eq!(geometry::index_at(gx, gy, 6), None);

    let top_label = geometry::label_point(0, 7);
    assert!(top_label.1 < 0.0 && top_label.1 > -OUTER);

    let clamped = geometry::clamp_center(Some((2.0, 2.0)), 800.0, 600.0);
    assert!((clamped.0 - (BACKDROP + 10.0)).abs() < 1e-4);
    assert!((clamped.1 - (BACKDROP + 10.0)).abs() < 1e-4);
}

#[test]
fn root_actions_conversion_sub_entries_and_dense_flag() {
    let mut wheel = ActionWheel::default();
    wheel.open_at(
        sample_target("photo.jpg", "jpg"),
        Some((300.0, 250.0)),
        (800.0, 600.0),
        Mode::Actions,
    );
    assert_eq!(wheel.items.len(), 7);
    assert!(wheel.is_dense());
    assert_eq!(wheel.center_text(), "Actions");

    // Clicking Convert petal enters convert mode and populates image targets minus jpg.
    let convert_idx = wheel
        .items
        .iter()
        .position(|i| i.id == "convert")
        .expect("convert petal present");
    assert!(wheel.choose(convert_idx).is_none());
    assert_eq!(wheel.mode, Some(Mode::Convert));
    assert_eq!(wheel.highlighted, None);
    assert_eq!(wheel.items.len(), 7);
    assert!(wheel.is_dense());
    assert_eq!(wheel.items[0].format, Some("png"));
    assert_eq!(wheel.center_text(), "Convert");
    assert_eq!(wheel.center_sub_text(), "Esc to go back");

    // Choosing PNG returns Convert { path, format: "png" } and closes wheel.
    let choice = wheel.choose(0).expect("format choice");
    assert!(!wheel.opened);
    assert_eq!(
        choice,
        WheelChoice::Convert {
            path: "/files/photo.jpg".into(),
            format: "png",
        }
    );
}

#[test]
fn non_convertible_target_hides_convert_and_office_stays_nondense() {
    let mut wheel = ActionWheel::default();
    wheel.open_at(
        Target {
            side: 0,
            path: None,
            ext: None,
            capture: WheelCapture::default(),
        },
        None,
        (800.0, 600.0),
        Mode::Actions,
    );
    assert_eq!(wheel.items.len(), 6);
    assert!(!wheel.is_dense());
    assert!(!wheel.items.iter().any(|i| i.id == "convert"));
    wheel.toggle_convert();
    assert_eq!(
        wheel.mode,
        Some(Mode::Actions),
        "cannot enter convert without convertible file"
    );

    wheel.open_at(
        sample_target("deck.docx", "docx"),
        None,
        (800.0, 600.0),
        Mode::Convert,
    );
    assert_eq!(wheel.items.len(), 1);
    assert!(!wheel.is_dense());
    assert_eq!(wheel.items[0].format, Some("pdf"));
}

#[test]
fn hover_reuses_cached_sector_paths_and_step_wraps() {
    let mut wheel = ActionWheel::default();
    wheel.open_at(
        sample_target("clip.mp4", "mp4"),
        Some((400.0, 300.0)),
        (1000.0, 800.0),
        Mode::Actions,
    );
    let _ = wheel.sector_paths(1.0);
    let count = wheel.items.len();
    assert_eq!(wheel.sector_paths(1.0).len(), count);

    wheel.step(-1);
    assert_eq!(wheel.highlighted, Some(count - 1));
    wheel.step(1);
    assert_eq!(wheel.highlighted, Some(0));

    let radius = (INNER + OUTER) * 0.5;
    let (px, py) = geometry::point_at(radius, geometry::angle_for(2, count));
    wheel.pointer_at(400.0 + px, 300.0 + py);
    assert_eq!(wheel.highlighted, Some(2));
    wheel.pointer_at(400.0, 300.0);
    assert_eq!(wheel.highlighted, None);
    assert!(!glyphs::mark("music").1.is_empty());
    assert!(!glyphs::mark("film").1.is_empty());
}

#[test]
fn geometry_and_hit_testing_scale_proportionally_with_typeface_size() {
    let ui_scale = geometry::ui_scale_from_base(18.0);
    assert!((ui_scale - 1.5).abs() < 1e-4);
    let scaled = geometry::WheelMetrics::for_scale(ui_scale);
    assert!((scaled.inner - INNER * 1.5).abs() < 1e-3);
    assert!((scaled.outer - OUTER * 1.5).abs() < 1e-3);
    assert!((scaled.backdrop - BACKDROP * 1.5).abs() < 1e-3);

    let mut wheel = ActionWheel::default();
    wheel.open_at(
        sample_target("photo.jpg", "jpg"),
        Some((400.0, 300.0)),
        (1200.0, 900.0),
        Mode::Actions,
    );
    wheel.sync_layout((1200.0, 900.0), ui_scale);
    let mid = (scaled.inner + scaled.outer) * 0.5;
    let (px, py) = geometry::point_at(mid, geometry::angle_for(0, wheel.items.len()));
    wheel.pointer_at(wheel.center.0 + px, wheel.center.1 + py);
    assert_eq!(wheel.highlighted, Some(0));
    assert!(super::view::hit_outside_dial(
        &wheel,
        wheel.center.0 + scaled.backdrop + 2.0,
        wheel.center.1
    ));
    assert!(!super::view::hit_outside_dial(
        &wheel,
        wheel.center.0 + scaled.backdrop - 2.0,
        wheel.center.1
    ));
}
