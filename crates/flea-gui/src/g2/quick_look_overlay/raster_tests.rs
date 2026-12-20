use super::for_name;
use gpui::SvgRenderer;
use std::sync::Arc;

const DXF: &[u8] =
    b"0\nSECTION\n2\nENTITIES\n0\nLINE\n8\n0\n10\n0\n20\n0\n11\n10\n21\n10\n0\nENDSEC\n0\nEOF\n";

#[test]
fn dxf_raster_draws_bgra_pixels_and_refuses_garbage() {
    let renderer = SvgRenderer::new(Arc::new(()));
    let image = for_name("plan.dxf", renderer.clone())(DXF, (64, 48)).expect("dxf raster");
    let size = image.size(0);
    assert_eq!((size.width.0 as u32, size.height.0 as u32), (64, 48));
    let bytes = image.as_bytes(0).expect("pixels");
    assert_eq!(bytes.len(), 64 * 48 * 4);
    let chunks = bytes.as_chunks::<4>().0;
    assert!(chunks.iter().all(|p| p[3] == 255), "opaque canvas");
    let first = chunks[0];
    assert!(
        chunks.iter().any(|p| *p != first),
        "the line is drawn on the canvas"
    );
    assert!(for_name("plan.dxf", renderer)(b"not a dxf drawing", (64, 48)).is_err());
}
