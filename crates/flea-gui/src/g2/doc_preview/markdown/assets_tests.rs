use super::*;
use crate::tiff_preview_fixtures as fixtures;

#[test]
fn inline_tiffs_obey_the_shared_and_in_process_budgets() {
    use image::ImageEncoder;

    for bytes in fixtures::oversized() {
        assert_eq!(
            draw_tiff(&bytes).unwrap_err(),
            "TIFF exceeds the decode budget"
        );
    }
    let (width, height) = (4096, 4097);
    let mut over_pixels = Vec::new();
    image::codecs::tiff::TiffEncoder::new(std::io::Cursor::new(&mut over_pixels))
        .write_image(
            &vec![0; (width * height) as usize],
            width,
            height,
            image::ExtendedColorType::L8,
        )
        .unwrap();
    let svg = SvgRenderer::new(Arc::new(()));
    assert!(Image::from_bytes(ImageFormat::Tiff, over_pixels.clone())
        .to_image_data(svg.clone())
        .is_ok());
    assert!(draw(&over_pixels, 2., &svg).is_none());
    let over_bytes = fixtures::directory(true, (4_000, 4_000), 3, 32, 1);
    for bytes in [over_pixels, over_bytes] {
        assert!(draw_tiff(&bytes)
            .unwrap_err()
            .contains("outside the decode bound"));
    }
}

#[test]
fn small_inline_tiffs_keep_their_natural_size() {
    let svg = SvgRenderer::new(Arc::new(()));
    for big in [false, true] {
        for (orientation, expected) in [(1, (2., 1.)), (6, (1., 2.))] {
            let (_, natural) = draw(&fixtures::small(big, orientation), 2., &svg).unwrap();
            assert_eq!(natural, expected);
        }
    }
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
