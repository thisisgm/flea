//! The plate a file that names no printer stands on: how much of it a part fills, and how finely it is ruled.
use super::camera::Home;
use super::scene::{cell_mm, plate_rect, PlateRect, Scene};

/// A box's twelve faces from its lowest to its highest corner.
fn part(x: f32, y: f32, z: f32) -> Scene {
    let positions = (0..8)
        .map(|at| [[0., x][at & 1], [0., y][at >> 1 & 1], [0., z][at >> 2]])
        .collect();
    let triangles = [
        [0, 2, 1], [1, 2, 3], [4, 5, 6], [5, 7, 6], [0, 1, 4], [1, 5, 4],
        [2, 6, 3], [3, 6, 7], [0, 4, 2], [2, 4, 6], [1, 3, 5], [3, 7, 5],
    ]
    .into();
    Scene { positions, triangles, ..Scene::default() }
}

#[test]
fn a_small_part_fills_as_much_of_its_plate_as_a_large_one() {
    for size in [0.5, 3., 10., 20., 60., 200.] {
        let home = Home::new(&part(size, size, size), 0).unwrap();
        let share = size / home.rect.w;
        assert!((0.59..=0.84).contains(&share), "{size} mm fills {share} of its plate");
        // The part's width in the start view, which 20 mm around a 10 mm cube held to about a tenth of the frame.
        let view = home.view(720., 480.);
        let basis = view.basis();
        let left = view.project(&basis, [size, 0., 0.])[0];
        let right = view.project(&basis, [0., size, 0.])[0];
        assert!((right - left).abs() >= 0.3 * 480., "{size} mm is {} px wide", right - left);
    }
}

#[test]
fn a_footprints_margin_follows_its_longer_side_up_to_two_cells() {
    let margin = |x, y| -plate_rect([0., 0., 0.], [x, y, 5.], None, [0., 0.]).x;
    assert!((margin(12., 3.) - 4.).abs() < 1e-4);
    assert!((margin(3., 12.) - 4.).abs() < 1e-4);
    assert_eq!(margin(60., 40.), 20.);
    assert_eq!(margin(400., 10.), 20.);
    // A model with no footprint still stands on a plate.
    assert_eq!(margin(0., 0.), 20.);
}

#[test]
fn a_small_plate_is_ruled_in_finer_cells() {
    let cell = |side| cell_mm(&PlateRect { x: 0., y: 0., w: side, h: side / 2. });
    for (side, wanted) in [(256., 10.), (100., 10.), (50., 10.), (40., 5.), (16.7, 2.), (5., 1.), (2., 0.2)] {
        assert!((cell(side) - wanted).abs() < 1e-3, "{side} mm is ruled every {}", cell(side));
    }
}

#[test]
fn models_are_known_by_the_extensions_the_3d_view_opens() {
    for name in ["cube.stl", "Benchy.STL", "plate.3mf", "a.b.GcOdE", "x.bgcode", "y.glb"] {
        assert!(super::is_model(name), "{name}");
    }
    for name in ["stl", "cube.stl.zip", "notes.txt", "a.g", ""] {
        assert!(!super::is_model(name), "{name}");
    }
}
