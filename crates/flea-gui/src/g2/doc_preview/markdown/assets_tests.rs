use super::*;

fn image_of(bytes: usize) -> RenderImage {
    let pixels = image::RgbaImage::from_raw((bytes / 4) as u32, 1, vec![0; bytes]).unwrap();
    RenderImage::new(vec![image::Frame::new(pixels)])
}

#[test]
fn a_document_full_of_pictures_draws_the_rest_small_and_then_none() {
    let mut budget = Budget::default();
    assert_eq!(budget.pixels(1), Some(STILL_PIXELS));
    budget.hold(&image_of(400));
    assert_eq!(budget.held, 400, "every byte the picture holds is counted");
    budget.held = FULL_SIZE_BYTES;
    assert_eq!(budget.pixels(1), Some(SMALL_PIXELS));
    budget.held = DOCUMENT_BYTES;
    assert_eq!(budget.pixels(1), None);
    assert_eq!(
        budget.pixels(2),
        Some(STILL_PIXELS),
        "the next document starts over"
    );
}

// The whole path a document's picture takes: the thread, the contained open, the child's wire.
#[test]
fn a_picture_is_drawn_from_its_folder_and_never_through_a_link_out_of_it() {
    let fixture = crate::dirwake::tests::scratch("md-assets");
    let (docs, secret) = (fixture.path().join("docs"), fixture.path().join("secret"));
    std::fs::create_dir(&docs).unwrap();
    std::fs::create_dir(&secret).unwrap();
    image::RgbaImage::from_pixel(6, 4, image::Rgba([10, 20, 30, 255]))
        .save(docs.join("in.png"))
        .unwrap();
    std::fs::copy(docs.join("in.png"), secret.join("out.png")).unwrap();
    std::os::unix::fs::symlink(secret.join("out.png"), docs.join("link.png")).unwrap();
    std::os::unix::fs::symlink(&secret, docs.join("folder")).unwrap();
    std::os::unix::fs::symlink("in.png", docs.join("near.png")).unwrap();
    let decoder = Decoder::spawn(SvgRenderer::new(Arc::new(())));
    let natural = |name: &str, limit: u64| {
        decoder.picture(1, name.into(), (docs.join(name), docs.clone()), 1., limit);
        match decoder.decoded.recv_blocking().unwrap() {
            Decoded::Picture { image, .. } => image.map(|(_, natural)| natural),
            Decoded::Svg { .. } => panic!("a picture was asked"),
        }
    };
    assert_eq!(natural("in.png", MAX_FILE_BYTES), Some((6., 4.)));
    assert_eq!(natural("near.png", MAX_FILE_BYTES), Some((6., 4.)));
    assert_eq!(
        natural("link.png", MAX_FILE_BYTES),
        None,
        "a link out of the folder"
    );
    assert_eq!(
        natural("folder/out.png", MAX_FILE_BYTES),
        None,
        "a folder that is one"
    );
    assert_eq!(
        natural("near.png", MAX_FILE_BYTES - 1),
        None,
        "no link before the open"
    );
    assert_eq!(natural("in.png", 10), None, "a file past its limit");
}

// A figure's natural size, decoded from an SVG that names 30 by 18 logical pixels at a window scale.
fn figure_size(scale: f32) -> (f32, f32) {
    let decoder = Decoder::spawn(SvgRenderer::new(Arc::new(())));
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="30" height="18"><rect width="30" height="18"/></svg>"#;
    decoder.svg(1, Art::Figure(0), svg.into(), scale);
    match decoder
        .decoded
        .recv_blocking()
        .expect("the decoder answers")
    {
        Decoded::Svg {
            image: Some((_, natural)),
            ..
        } => natural,
        _ => panic!("the figure decodes"),
    }
}

#[test]
fn an_svg_figure_keeps_its_own_size_at_every_window_scale() {
    // GPUI rasterises an SVG at twice the asked scale, so dividing by the window scale alone doubled every diagram (EY-41).
    assert_eq!(figure_size(1.), (30., 18.));
    assert_eq!(figure_size(2.), (30., 18.));
}

#[test]
fn a_figure_with_an_open_ticket_is_asked() {
    let mut doc = super::super::doc::Doc::default();
    assert!(!doc.figure_asked(2));
    doc.figure_tickets.insert(7, 2);
    assert!(doc.figure_asked(2));
    assert!(!doc.figure_asked(3));
}
