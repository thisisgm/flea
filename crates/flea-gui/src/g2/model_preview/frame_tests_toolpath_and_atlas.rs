use super::*;

pub(super) fn spiral(layers: usize, per_layer: usize) -> Scene {
    let mut s = Scene {
        bed: Some([250., 210.]),
        ..Scene::default()
    };
    for l in 0..layers {
        let z = 0.2 * (l + 1) as f32;
        let start = s.segments.len() as u32;
        let mut prev = [125., 105., z];
        for k in 0..per_layer {
            let a = k as f32 * 0.07;
            let r = 4. + 90. * k as f32 / per_layer as f32;
            let p = [125. + r * a.cos(), 105. + r * a.sin(), z];
            s.segments.push(Segment {
                a: prev,
                b: p,
                extrude: true,
            });
            prev = p;
        }
        s.layers.push(Layer {
            segments: start..s.segments.len() as u32,
            z,
        });
    }
    s
}

#[test]
fn a_four_million_segment_print_draws_within_the_toolpath_budget() {
    let mut live = Live::new(Surface::QuickLook);
    live.set(
        Some(Model::build(spiral(2_000, 2_000), 0, DARK).unwrap()),
        false,
    );
    let host = Host {
        animations: false,
        ..Host::default()
    };
    let job = live
        .frame(0., &host, (900., 545.), 1., DARK)
        .job
        .expect("the first frame");
    land(&mut live, job);
    let drawn = live.counters.last.segments;
    assert!(
        drawn > 0 && drawn <= TOOLPATH_SEGMENTS + 2_000,
        "drew {drawn} of 4000000 extrusions"
    );
}

#[test]
fn a_part_far_from_the_origin_previews_like_one_at_the_origin() {
    let picture = |scene: Scene| {
        let mut live = Live::new(Surface::QuickLook);
        live.set(Some(Model::build(scene, 0, DARK).unwrap()), false);
        let job = live
            .frame(0., &Host::default(), (300., 200.), 1., DARK)
            .job
            .expect("the first frame");
        land(&mut live, job).0
    };
    let origin = picture(stl_box([0., 0., 0.], [100., 80., 40.]));
    assert!(
        picture(stl_box([15_000., 0., 0.], [15_100., 80., 40.])) == origin,
        "a part at x = 15 m"
    );
    // Corners exact in f32 at 1e9 mm (a 64 mm step there), so the two pictures match bit for bit.
    let origin = picture(stl_box([0., 0., 0.], [128., 128., 40.]));
    assert!(
        picture(stl_box([1e9 - 128., 1e9 - 128., 0.], [1e9, 1e9, 40.])) == origin,
        "a part at the parser's 1e9 mm"
    );
}

#[gpui::test]
fn moving_frames_reuse_their_pixel_buffers_through_the_atlas(cx: &mut TestAppContext) {
    let (h, _) = open(cx, Surface::QuickLook, true);
    load(cx, h, "/p/bracket.stl", "/c/bracket.3d", "stl");
    let counters = |cx: &mut TestAppContext| with(cx, h, |v, _| v.live.borrow().counters);
    for _ in 0..10 {
        frame(cx, h);
        cx.run_until_parked();
    }
    let warm = counters(cx);
    for _ in 0..30 {
        frame(cx, h);
        cx.run_until_parked();
    }
    let c = counters(cx);
    assert!(c.rasters >= warm.rasters + 20, "{c:?}");
    assert!(
        warm.pixel_allocations <= 3,
        "a buffer drawing, one on screen and one leaving the atlas: {warm:?}"
    );
    assert_eq!(
        c.pixel_allocations, warm.pixel_allocations,
        "warm moving frames grow no pixel buffer: {c:?}"
    );
    assert_eq!(
        c.recycled - warm.recycled,
        c.rasters - warm.rasters,
        "each picture that leaves the screen gives its buffer back: {c:?}"
    );
}

#[test]
fn a_warm_moving_frame_reaches_gpui_without_a_decode_or_a_new_buffer() {
    let mut live = Live::new(Surface::QuickLook);
    live.set(
        Some(Model::build(stl_box([20., 20., 0.], [80., 60., 40.]), 0, DARK).unwrap()),
        false,
    );
    let mut counts = Vec::new();
    for i in 0..8 {
        let job = live
            .frame(i as f64 / 60., &Host::default(), (900., 545.), 2., DARK)
            .job
            .expect("a moving frame");
        let before = crate::list::bench::allocations();
        let mut drawn = job.draw();
        let image = drawn.picture().expect("the frame's picture");
        counts.push(crate::list::bench::allocations() - before);
        assert!(live.finish(drawn));
        live.recycle(image);
    }
    assert!(
        counts[0] > 1,
        "the first frame sizes its buffers: {counts:?}"
    );
    assert!(counts[1..].iter().all(|&n| n == 1), "a warm frame allocates only the picture's shared handle, so no decode runs and no buffer grows: {counts:?}");
}

#[gpui::test]
fn the_handed_over_pixels_are_the_bytes_the_ppm_decode_gave(cx: &mut TestAppContext) {
    let svg = cx.update(|cx| cx.svg_renderer());
    let model = Model::build(stl_box([20., 20., 0.], [80., 60., 40.]), 0, DARK).unwrap();
    let (view, rect, _) = camera::home(&model.scene, 0, 450., 272.).unwrap();
    for ss in [1, 2] {
        let mut raster = Raster::default();
        raster.resize(450, 272, ss);
        raster.render(
            &model.scene,
            &model.prepared,
            0,
            &view,
            &Style {
                palette: DARK,
                wire: None,
                layer: None,
                plate: Some(rect),
                ground: Some(DARK.ground),
            },
        );
        let (mut rgb, mut bgra) = (Vec::new(), Vec::new());
        raster.rgb_into(&mut rgb);
        raster.frame_into(&mut bgra);
        let mut ppm = b"P6\n450 272\n255\n".to_vec();
        ppm.extend(rgb);
        let decoded = gpui::Image::from_bytes(gpui::ImageFormat::PNM, ppm)
            .to_image_data(svg.clone())
            .unwrap();
        let handed = gpui::RenderImage::from_bgra(450, 272, bgra).unwrap();
        assert!(
            decoded.as_bytes(0) == handed.as_bytes(0),
            "{ss} samples a side: the atlas gets the same bytes the decode gave"
        );
    }
}
