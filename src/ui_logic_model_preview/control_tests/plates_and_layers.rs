use super::*;

fn kit() -> Scene {
    let mut s = bracket();
    let base = s.triangles.len() as u32;
    let knob = stl_box([150., 150., 0.], [180., 180., 16.]);
    let at = s.positions.len() as u32;
    s.positions.extend(knob.positions);
    s.triangles
        .extend(knob.triangles.iter().map(|t| t.map(|i| i + at)));
    s.plates = vec![0..base, base..s.triangles.len() as u32];
    s
}

#[test]
fn plates_step_with_wrapping_and_a_single_plate_ignores_the_keys() {
    let s = kit();
    let v = Viewer::new(Surface::QuickLook, &s, 0, W, H).unwrap();
    assert_eq!(v.plates(), 2);
    let mut v2 = v.clone();
    assert!(v2.act(Action::PlateNext, 0., true));
    assert_eq!(
        (
            v.stepped_plate(Action::PlateNext),
            v.stepped_plate(Action::PlatePrevious)
        ),
        (1, 1)
    );
    let second = Viewer::new(Surface::QuickLook, &s, 1, W, H).unwrap();
    assert_eq!(
        (second.plate, second.stepped_plate(Action::PlateNext)),
        (1, 0)
    );
    assert_eq!(
        Viewer::new(Surface::QuickLook, &s, 9, W, H).unwrap().plate,
        1,
        "an out of range plate clamps"
    );
    let mut single = look();
    assert!(
        !single.act(Action::PlateNext, 0., true) && !single.act(Action::PlatePrevious, 0., true)
    );
}

fn print() -> Scene {
    let mut s = Scene::default();
    for k in 0..240 {
        let z = 0.2 * (k + 1) as f32;
        let first = s.segments.len() as u32;
        s.segments.push(Segment {
            a: [100., 100., z],
            b: [120., 100., z],
            extrude: true,
        });
        s.layers.push(Layer {
            segments: first..first + 1,
            z,
        });
    }
    s.bed = Some([250., 210.]);
    s
}

#[test]
fn layers_step_within_their_bounds_and_the_row_seeks_them() {
    let mut v = Viewer::new(Surface::QuickLook, &print(), 0, W, H).unwrap();
    assert_eq!(
        (v.layer, v.layers()),
        (Some(239), 240),
        "a print opens whole, at its top layer"
    );
    assert!(
        !v.act(Action::LayerUp, 0., true),
        "the top layer is the last"
    );
    assert!(v.act(Action::LayerDown, 0., true));
    assert_eq!(v.layer, Some(238));
    assert!(v.seek_layer(128. / 240.));
    assert_eq!(v.layer, Some(127));
    assert!((v.layer_share().unwrap() - 128. / 240.).abs() < 1e-6);
    v.seek_layer(-5.);
    assert_eq!(v.layer, Some(0));
    assert!(
        !v.act(Action::LayerDown, 0., true),
        "the first layer is the floor"
    );
    assert!(
        !v.act(Action::Wireframe, 0., true),
        "a toolpath has no wireframe"
    );
    let mut mesh = look();
    assert!(!mesh.act(Action::LayerUp, 0., true) && mesh.layer.is_none());
    assert!(mesh.act(Action::Wireframe, 0., true) && mesh.wire);
}

#[test]
fn a_resize_reframes_home_and_a_view_at_home_follows() {
    let s = bracket();
    let mut v = look();
    v.resize(600., 400.);
    assert_eq!(v.view, v.home);
    assert_eq!(v.home, camera::home(&s, 0, 600., 400.).unwrap().0);
    v.view.az += 1.;
    v.resize(700., 400.);
    assert_ne!(v.view, v.home);
}

#[test]
fn the_preview_contexts_action_names_map_to_moves() {
    for (name, want) in [
        ("seekBack", Action::OrbitLeft),
        ("seekForward", Action::OrbitRight),
        ("zoomIn", Action::ZoomIn),
        ("zoomOut", Action::ZoomOut),
        ("zoomFit", Action::Reset),
        ("playPause", Action::ToggleTurn),
        ("toggleWrap", Action::Wireframe),
        ("tabPrevious", Action::PlatePrevious),
        ("tabNext", Action::PlateNext),
        ("pageUp", Action::LayerUp),
        ("pageDown", Action::LayerDown),
    ] {
        assert_eq!(action(name), Some(want), "{name}");
    }
    for name in ["cursorDown", "escape", "preview", ""] {
        assert_eq!(action(name), None, "{name}");
    }
}

#[test]
fn an_empty_scene_has_no_view() {
    assert!(Viewer::new(Surface::QuickLook, &Scene::default(), 0, W, H).is_none());
}

#[test]
fn held_still_nothing_turns_or_glides_and_moves_land_on_the_next_frame() {
    let mut v = look();
    v.opened(0., true);
    assert!(v.spinning());
    v.hold(true);
    assert!(!v.spinning(), "the switch stops the turn where it is");
    v.opened(1., true);
    assert!(!v.spinning(), "and it does not start again while held");
    v.press(2.);
    for k in 1..=6 {
        v.drag(-10., 0., false, 2. + k as f64 * 0.016);
    }
    v.release(false, 2.1);
    assert!(!v.moving(), "a released drag does not glide");
    let from = v.view.az;
    assert!(v.act(Action::OrbitLeft, 3., true));
    assert!(
        (v.view.az - from - ORBIT_KEY).abs() < 1e-4,
        "the orbit lands on input"
    );
    assert!(!v.moving());
    v.act(Action::Reset, 4., true);
    assert_eq!((v.view.el, v.view.scale), (v.home.el, v.home.scale));
    assert!(!v.moving());
    v.hold(false);
    v.opened(5., true);
    assert!(v.spinning(), "motion back on lets the turn start again");
}
