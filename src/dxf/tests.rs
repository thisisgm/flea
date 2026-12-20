use super::bounds;
use super::color::canvas_rgb;
use super::entities;
use super::geometry::{self, Primitive};
use super::{header_aspect, render_thumbnail, CanvasStyle, Rendered};

mod extras;
mod rendering;
mod rendering_3d;

fn e(name: &str, props: &str) -> String {
    format!("0\n{name}\n{props}")
}

fn doc(tables: &str, blocks: &str, body: &str) -> Vec<u8> {
    let mut s = String::new();
    if !tables.is_empty() {
        s.push_str("0\nSECTION\n2\nTABLES\n");
        s.push_str(tables);
        s.push_str("0\nENDSEC\n");
    }
    if !blocks.is_empty() {
        s.push_str("0\nSECTION\n2\nBLOCKS\n");
        s.push_str(blocks);
        s.push_str("0\nENDSEC\n");
    }
    s.push_str("0\nSECTION\n2\nENTITIES\n");
    s.push_str(body);
    s.push_str("0\nENDSEC\n0\nEOF\n");
    s.into_bytes()
}

fn ascii(body: &str) -> Vec<u8> {
    doc("", "", body)
}

fn non_bg(r: &Rendered, style: CanvasStyle) -> usize {
    let bg = canvas_rgb(style);
    r.pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[0] != bg[0] || p[1] != bg[1] || p[2] != bg[2])
        .count()
}

fn parse_prims(bytes: &[u8]) -> Vec<Primitive> {
    let d = entities::parse_document(bytes).unwrap();
    geometry::flatten(&d, 256).unwrap()
}

fn assert_point(actual: [f64; 2], expected: [f64; 2]) {
    assert!(
        actual.into_iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-12),
        "expected {expected:?}, got {actual:?}"
    );
}

#[test]
fn header_aspect_uses_extents_and_clamps() {
    let head = b"0\nSECTION\n2\nHEADER\n9\n$EXTMIN\n10\n0\n20\n0\n9\n$EXTMAX\n10\n20\n20\n5\n0\nENDSEC\n";
    assert_eq!(header_aspect(head), Some((1000, 250)));
    let lim = b"0\nSECTION\n2\nHEADER\n9\n$LIMMIN\n10\n0\n20\n0\n9\n$LIMMAX\n10\n1\n20\n6\n0\nENDSEC\n";
    assert_eq!(header_aspect(lim), Some((167, 1000)));
    let wide = b"0\nSECTION\n2\nHEADER\n9\n$EXTMIN\n10\n0\n20\n0\n9\n$EXTMAX\n10\n100\n20\n1\n0\nENDSEC\n";
    assert_eq!(header_aspect(wide), Some((1000, 167)));
    assert_eq!(header_aspect(b"0\nSECTION\n2\nENTITIES\n"), Some((1000, 750)));
    assert_eq!(header_aspect(b"AutoCAD Binary DXF\r\n\x1a\0"), Some((1000, 750)));
    assert_eq!(header_aspect(b"hello world\n"), None);
    assert_eq!(header_aspect(b""), None);
}

#[test]
fn every_entity_renders() {
    let entities = [
        e("LINE", "8\n0\n10\n0\n20\n0\n11\n4\n21\n2\n"),
        e("LWPOLYLINE", "8\n0\n70\n1\n10\n0\n20\n0\n42\n1\n10\n4\n20\n0\n10\n4\n20\n4\n10\n0\n20\n4\n"),
        e("POLYLINE", "8\n0\n70\n1\n") + &e("VERTEX", "8\n0\n10\n0\n20\n0\n")
            + &e("VERTEX", "8\n0\n10\n4\n20\n0\n42\n1\n") + &e("VERTEX", "8\n0\n10\n4\n20\n4\n")
            + &e("SEQEND", ""),
        e("CIRCLE", "8\n0\n10\n2\n20\n2\n40\n2\n"),
        e("ARC", "8\n0\n10\n2\n20\n2\n40\n2\n50\n0\n51\n180\n"),
        e("ELLIPSE", "8\n0\n10\n2\n20\n2\n11\n2\n21\n0\n40\n0.5\n41\n0\n42\n6.2\n"),
        e("SPLINE", "8\n0\n71\n2\n70\n0\n10\n0\n20\n0\n10\n2\n20\n3\n10\n4\n20\n0\n41\n1\n41\n1\n41\n1\n40\n0\n40\n1\n40\n2\n40\n3\n40\n4\n40\n5\n"),
        e("SOLID", "8\n0\n10\n0\n20\n0\n11\n4\n21\n0\n12\n0\n22\n4\n13\n4\n23\n4\n"),
        e("TRACE", "8\n0\n10\n0\n20\n0\n11\n4\n21\n0\n12\n0\n22\n4\n13\n4\n23\n4\n"),
        e("3DFACE", "8\n0\n10\n0\n20\n0\n11\n4\n21\n0\n12\n4\n22\n4\n13\n0\n23\n4\n"),
        e("POINT", "8\n0\n10\n2\n20\n2\n"),
    ];
    for body in &entities {
        let bytes = ascii(body);
        let r = render_thumbnail(&bytes, 64).unwrap();
        assert!(r.width <= 64 && r.height <= 64);
        assert_eq!(r.pixels.len(), (r.width * r.height * 4) as usize);
        assert!(r.pixels.iter().skip(3).step_by(4).all(|&a| a == 255));
        assert!(r.pixels.iter().any(|&x| x != 0));
        assert!(r.pixels.as_chunks::<4>().0.iter().any(|p| p[3] == 255));
    }
    let mut all = String::new();
    for body in &entities {
        all.push_str(body);
    }
    let full = ascii(&all);
    let r = render_thumbnail(&full, 256).unwrap();
    assert!(r.width <= 256 && r.height <= 256);
    assert!(non_bg(&r, CanvasStyle::DarkCad) > 200);
    let big = ascii(&e("LINE", "8\n0\n10\n0\n20\n0\n11\n10\n21\n0\n"));
    let wide = render_thumbnail(&big, 1024).unwrap();
    assert_eq!(wide.width, 1024);
    assert_eq!(wide.height, 171);
}

#[test]
fn spline_fallback_and_bulge_geometry() {
    let spline = ascii(&e("SPLINE", "8\n0\n71\n3\n10\n0\n20\n0\n10\n5\n20\n5\n10\n10\n20\n0\n11\n0\n21\n0\n11\n10\n21\n0\n"));
    assert!(non_bg(&render_thumbnail(&spline, 96).unwrap(), CanvasStyle::DarkCad) > 10);
    let bulge = ascii(&e("LWPOLYLINE", "8\n0\n10\n0\n20\n0\n42\n1\n10\n10\n20\n0\n"));
    let straight = ascii(&e("LINE", "8\n0\n10\n0\n20\n0\n11\n10\n21\n0\n"));
    let rb = render_thumbnail(&bulge, 128).unwrap();
    let rs = render_thumbnail(&straight, 128).unwrap();
    assert!(rb.height > 20 && rb.height < 128);
    assert!(rs.height < rb.height);
    assert!(non_bg(&rb, CanvasStyle::DarkCad) > non_bg(&rs, CanvasStyle::DarkCad));
}

#[test]
fn insert_nesting_minsert_and_cycles() {
    let blocks = e("BLOCK", "8\n0\n2\nB\n70\n0\n10\n0\n20\n0\n")
        + &e("LINE", "8\n0\n10\n0\n20\n0\n11\n1\n21\n0\n") + &e("ENDBLK", "")
        + &e("BLOCK", "8\n0\n2\nA\n70\n0\n10\n0\n20\n0\n")
        + &e("LINE", "8\n0\n10\n0\n20\n0\n11\n2\n21\n0\n")
        + &e("INSERT", "8\n0\n2\nB\n10\n0\n20\n2\n") + &e("ENDBLK", "")
        + &e("BLOCK", "8\n0\n2\nLOOP\n70\n0\n10\n0\n20\n0\n")
        + &e("INSERT", "8\n0\n2\nLOOP\n10\n0\n20\n0\n")
        + &e("LINE", "8\n0\n10\n0\n20\n0\n11\n1\n21\n0\n") + &e("ENDBLK", "");
    let body = e("INSERT", "8\n0\n2\nA\n10\n0\n20\n0\n")
        + &e("INSERT", "8\n0\n2\nLOOP\n10\n10\n20\n0\n");
    let prims = parse_prims(&doc("", &blocks, &body));
    assert_eq!(prims.len(), 3);
    let m = doc("", &blocks, &e("INSERT", "8\n0\n2\nB\n10\n0\n20\n0\n70\n2\n71\n1\n44\n3\n45\n0\n"));
    let prims = parse_prims(&m);
    assert_eq!(prims.len(), 2);
    match (&prims[0], &prims[1]) {
        (Primitive::Segment { a: a0, b: b0, .. }, Primitive::Segment { a: a1, .. }) => {
            assert!((a1[0] - a0[0] - 3.0).abs() < 1e-9);
            assert!((b0[0] - a0[0] - 1.0).abs() < 1e-9);
        }
        _ => panic!("expected segments"),
    }
    let bomb = e("INSERT", "8\n0\n2\nB\n70\n100\n71\n100\n44\n1\n45\n1\n");
    let prims = parse_prims(&doc("", &blocks, &bomb));
    assert_eq!(prims.len(), 1024);
    let nested = render_thumbnail(&doc("", &blocks, &body), 96).unwrap();
    assert!(non_bg(&nested, CanvasStyle::DarkCad) > 10);
}

#[test]
fn visibility_and_model_paper_fallback() {
    let tables = "0\nTABLE\n2\nLAYER\n".to_owned()
        + &e("LAYER", "2\nHIDDEN\n70\n0\n62\n-7\n")
        + &e("LAYER", "2\nFROZEN\n70\n1\n62\n2\n")
        + "0\nENDTAB\n";
    let body = e("LINE", "8\nHIDDEN\n10\n0\n20\n0\n11\n4\n21\n0\n")
        + &e("LINE", "8\nFROZEN\n10\n0\n20\n0\n11\n4\n21\n2\n")
        + &e("LINE", "8\n0\n67\n1\n10\n0\n20\n0\n11\n4\n21\n4\n");
    let prims = parse_prims(&doc(&tables, "", &body));
    assert_eq!(prims.len(), 1);
    let paper = doc(&tables, "", &body);
    assert!(non_bg(&render_thumbnail(&paper, 64).unwrap(), CanvasStyle::DarkCad) > 0);
    let visible_body = e("LINE", "8\n0\n10\n0\n20\n0\n11\n4\n21\n0\n")
        + &e("LINE", "8\nHIDDEN\n10\n0\n20\n0\n11\n4\n21\n2\n")
        + &e("LINE", "8\n0\n67\n1\n10\n0\n20\n0\n11\n4\n21\n4\n");
    let visible_model = doc(&tables, "", &visible_body);
    assert_eq!(parse_prims(&visible_model).len(), 1);
}

#[test]
fn outlier_autofit_keeps_core_drawing() {
    let mut body = String::new();
    for i in 0..200 {
        let x = i as f64 * 0.2;
        body.push_str(&e("LINE", &format!("8\n0\n10\n{x}\n20\n0\n11\n{}\n21\n4\n", x + 0.1)));
    }
    body.push_str(&e("LINE", "8\n0\n10\n100000\n20\n0\n11\n100004\n21\n4\n"));
    let prims = parse_prims(&ascii(&body));
    let b = bounds::Bounds::compute(&prims).unwrap();
    assert!(b.min_x < 0.0 && b.max_x < 50.0);
    assert!(b.min_y >= 0.0 && b.max_y <= 4.0 + 1e-9);
    assert!(non_bg(&render_thumbnail(&ascii(&body), 128).unwrap(), CanvasStyle::DarkCad) > 100);
}
