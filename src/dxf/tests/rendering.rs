use super::{ascii, doc, e, parse_prims};
use crate::dxf::geometry::{self, Primitive};
use crate::dxf::{entities, render_canvas, render_thumbnail, CanvasStyle, ChannelOrder, DxfError};
use std::fmt::Write as _;

const HORIZONTAL: &str = "10\n0\n20\n0\n11\n10\n21\n0\n";
const PAPER: &str = "0\nLINE\n67\n1\n10\n0\n20\n0\n11\n0\n21\n10\n";
const HIDDEN_LAYER: &str = "0\nLAYER\n2\nWALLS\n62\n-7\n";

fn chair(layer: &str) -> String {
    e("BLOCK", "2\nChair\n") + &e("LINE", &format!("8\n{layer}\n{HORIZONTAL}")) + &e("ENDBLK", "")
}

fn only_segment(prims: &[Primitive], start: [f64; 2], end: [f64; 2]) {
    let [Primitive::Segment { a, b, .. }] = prims else {
        panic!("expected one segment, got {} primitives", prims.len());
    };
    assert_eq!((*a, *b), (start, end));
}

#[test]
fn invisible_model_line_falls_back_to_paper_endpoints() {
    let body = e("LINE", &format!("8\n0\n60\n1\n{HORIZONTAL}")) + PAPER;
    only_segment(&parse_prims(&ascii(&body)), [0.0, 0.0], [0.0, 10.0]);
}

#[test]
fn invisible_insert_suppresses_visible_children() {
    let drawing = doc("", &chair("0"), &e("INSERT", "2\nChair\n60\n1\n"));
    assert!(parse_prims(&drawing).is_empty());
}

#[test]
fn model_insert_with_only_hidden_children_falls_back_to_paper() {
    let body = e("INSERT", "2\nChair\n8\n0\n") + PAPER;
    let drawing = doc(HIDDEN_LAYER, &chair("WALLS"), &body);
    only_segment(&parse_prims(&drawing), [0.0, 0.0], [0.0, 10.0]);
}

#[test]
fn layer_and_block_names_match_case_insensitively() {
    let body = e("LINE", &format!("8\nwalls\n{HORIZONTAL}"))
        + &e("INSERT", "2\nCHAIR\n20\n4\n");
    let drawing = doc(HIDDEN_LAYER, &chair("0"), &body);
    only_segment(&parse_prims(&drawing), [0.0, 4.0], [10.0, 4.0]);
}

#[test]
fn non_finite_insert_transforms_skip_the_whole_instance() {
    for field in ["10\nNaN\n", "41\ninf\n", "50\n-inf\n", "44\nNaN\n"] {
        let body = e("INSERT", &format!("2\nChair\n{field}")) + PAPER;
        let drawing = doc("", &chair("0"), &body);
        only_segment(&parse_prims(&drawing), [0.0, 0.0], [0.0, 10.0]);
    }
}

#[test]
fn many_separate_inserts_fit_under_the_document_cap() {
    let mut body = String::new();
    for i in 0..2048 {
        write!(body, "0\nINSERT\n2\nChair\n10\n{}\n20\n{}\n", i % 64 * 16, i / 64 * 16)
            .unwrap();
    }
    let drawing = doc("", &chair("0"), &body);
    assert_eq!(parse_prims(&drawing).len(), 2048);
    assert!(render_thumbnail(&drawing, 256).is_ok());
    assert!(render_canvas(&drawing, 844, 615, CanvasStyle::DarkCad, ChannelOrder::Rgba).is_ok());
}

#[test]
fn repeated_canvas_sized_solids_exceed_the_raster_budget() {
    let solid = e("SOLID", "10\n0\n20\n0\n11\n10\n21\n0\n12\n0\n22\n10\n13\n0\n23\n10\n");
    let drawing = ascii(&solid.repeat(1024));
    assert!(render_thumbnail(&ascii(&solid), 512).is_ok());
    assert_eq!(
        render_thumbnail(&drawing, 512).unwrap_err(),
        DxfError::LimitExceeded
    );
}

#[test]
fn ascii_eof_ignores_trailing_whitespace_and_dos_marker() {
    let clean = ascii(&e("LINE", HORIZONTAL));
    let mut trailing = clean.clone();
    trailing.extend_from_slice(b" \t\r\n\r\n\x1a\r\n");
    let expected = render_thumbnail(&clean, 64).unwrap();
    let actual = render_thumbnail(&trailing, 64).unwrap();
    assert_eq!((actual.width, actual.height), (expected.width, expected.height));
    assert_eq!(actual.pixels, expected.pixels);
}

#[test]
fn circle_tessellation_scales_with_target_edge() {
    let drawing = entities::parse_document(&ascii(&e("CIRCLE", "40\n1000\n"))).unwrap();
    let small = geometry::flatten(&drawing, 256).unwrap();
    let large = geometry::flatten(&drawing, 4096).unwrap();
    assert!(large.len() > small.len());
    for (edge, prims) in [(256.0, small), (4096.0, large)] {
        for prim in prims {
            let Primitive::Segment { a, b, .. } = prim else {
                panic!("expected circle segments");
            };
            let midpoint_radius = ((a[0] + b[0]) * 0.5).hypot((a[1] + b[1]) * 0.5);
            let sagitta_px = (1000.0 - midpoint_radius) * edge / 2000.0;
            assert!(sagitta_px < 0.5, "{edge}px circle sagitta was {sagitta_px}px");
        }
    }
}

#[test]
fn linear_spline_preserves_every_zigzag_peak() {
    let mut props = String::from("71\n1\n40\n0\n");
    for x in 0..=256 {
        let y = if x % 2 == 0 { 0 } else { 100 };
        write!(props, "40\n{x}\n10\n{x}\n20\n{y}\n").unwrap();
    }
    props.push_str("40\n256\n");
    let prims = parse_prims(&ascii(&e("SPLINE", &props)));
    assert_eq!(prims.len(), 256);
    for (x, prim) in prims.iter().enumerate() {
        let Primitive::Segment { a, b, .. } = prim else {
            panic!("expected spline segments");
        };
        let y = if x % 2 == 0 { 0.0 } else { 100.0 };
        assert_eq!((*a, *b), ([x as f64, y], [x as f64 + 1.0, 100.0 - y]));
    }
}

#[test]
fn quadratic_spline_samples_the_interior_of_a_short_knot_span() {
    let mut props = String::from("71\n2\n");
    for knot in [0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.001, 1.001, 1.001] {
        write!(props, "40\n{knot}\n").unwrap();
    }
    for (x, y) in [(0, 0), (1, 0), (2, 0), (3, 0), (4, 100), (5, 0)] {
        write!(props, "10\n{x}\n20\n{y}\n").unwrap();
    }
    let prims = parse_prims(&ascii(&e("SPLINE", &props)));
    assert!(prims.iter().any(|prim| matches!(
        prim, Primitive::Segment { b, .. } if (b[1] - 50.0).abs() < 1e-9
    )));
}

#[test]
fn quadratic_spline_preserves_arch_across_512_and_513_spans() {
    for spans in [512usize, 513] {
        let mut props = String::from("71\n2\n40\n0\n40\n0\n40\n0\n");
        let tail = (spans - 1) as f64;
        for i in 0..spans {
            let br = 1.0 + i as f64 / tail;
            let mult = if i + 1 == spans { 3 } else { 2 };
            for _ in 0..mult {
                write!(props, "40\n{br:.12}\n").unwrap();
            }
        }
        props.push_str("10\n0\n20\n0\n10\n50\n20\n100\n10\n100\n20\n0\n");
        for i in 0..(spans - 1) {
            let a = 1.0 + i as f64 / tail;
            let b = 1.0 + (i + 1) as f64 / tail;
            write!(props, "10\n{:.12}\n20\n0\n10\n{:.12}\n20\n0\n", 50.0 * (a + b), 100.0 * b)
                .unwrap();
        }
        let prims = parse_prims(&ascii(&e("SPLINE", &props)));
        assert!(
            prims.iter().any(|prim| matches!(
                prim,
                Primitive::Segment { b, .. }
                    if (b[0] - 50.0).abs() < 1e-6 && (b[1] - 50.0).abs() < 1e-6
            )),
            "arch peak (50,50) vanished at {spans} spans"
        );
    }
}
