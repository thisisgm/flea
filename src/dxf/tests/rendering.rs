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
    for field in ["10\nNaN\n", "41\ninf\n", "43\ninf\n", "50\n-inf\n", "44\nNaN\n"] {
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

#[test]
fn dense_hole_plate_renders_at_4k() {
    let mut body = String::new();
    for y in 0..50 {
        for x in 0..50 {
            write!(body, "0\nCIRCLE\n10\n{}\n20\n{}\n40\n3\n", x * 10, y * 10).unwrap();
        }
    }
    let drawing = ascii(&body);
    let parsed = entities::parse_document(&drawing).unwrap();
    let (prims, attempts) = geometry::flatten_attempts(&parsed, 3840);
    assert_eq!(attempts, 2);
    assert_eq!(prims.unwrap().len(), 2500 * 48);
    let canvas =
        render_canvas(&drawing, 3840, 2160, CanvasStyle::DarkCad, ChannelOrder::Rgba).unwrap();
    assert_eq!((canvas.width, canvas.height), (3840, 2160));
}

#[test]
fn expanded_entity_cap_does_not_retry_at_4k() {
    let line = e("LINE", &format!("60\n1\n{HORIZONTAL}"));
    let blocks = e("BLOCK", "2\nHidden\n") + &line.repeat(2001) + &e("ENDBLK", "");
    let body = e("CIRCLE", "40\n1\n") + &e("INSERT", "2\nHidden\n70\n1024\n44\n1\n");
    let drawing = doc("", &blocks, &body);
    let parsed = entities::parse_document(&drawing).unwrap();
    let (prims, attempts) = geometry::flatten_attempts(&parsed, 3840);
    assert_eq!(attempts, 1);
    assert_eq!(prims.err(), Some(DxfError::LimitExceeded));
}

fn spline_block(first_x: &str, weight: &str) -> String {
    let mut props = String::from("71\n64\n");
    props.push_str(&"40\n0\n".repeat(65));
    props.push_str(&"40\n1\n".repeat(65));
    write!(props, "10\n{first_x}\n41\n{weight}\n").unwrap();
    for x in 1..65 {
        write!(props, "10\n{x}\n20\n{}\n41\n{weight}\n", x % 2).unwrap();
    }
    e("BLOCK", "2\nCurve\n") + &e("SPLINE", &props) + &e("ENDBLK", "")
}

#[test]
fn high_degree_spline_work_is_bounded_across_inserts() {
    let blocks = spline_block("0", "1e-300");
    let insert = e("INSERT", "2\nCurve\n");
    assert!(render_thumbnail(&doc("", &blocks, &insert), 256).is_ok());

    let drawing = doc("", &blocks, &insert.repeat(128));
    assert_eq!(
        render_canvas(&drawing, 3840, 2160, CanvasStyle::DarkCad, ChannelOrder::Rgba)
            .unwrap_err(),
        DxfError::LimitExceeded
    );
}

#[test]
fn invalid_spline_points_and_weights_are_skipped_before_inserts() {
    let body = e("LINE", HORIZONTAL) + &e("INSERT", "2\nCurve\n").repeat(128);
    for (first_x, weight) in [("NaN", "1"), ("0", "inf"), ("0", "0"), ("0", "-1")] {
        let drawing = doc("", &spline_block(first_x, weight), &body);
        only_segment(&parse_prims(&drawing), [0.0, 0.0], [10.0, 0.0]);
    }
}

#[test]
fn negative_extrusion_mirrors_curved_entities() {
    for (name, props) in [
        ("ARC", "10\n10\n20\n5\n40\n3\n50\n15\n51\n105\n"),
        ("CIRCLE", "10\n10\n20\n5\n40\n3\n"),
        ("LWPOLYLINE", "10\n10\n20\n5\n42\n1\n10\n20\n20\n5\n"),
    ] {
        let normal = parse_prims(&ascii(&e(name, props)));
        let mirrored = parse_prims(&ascii(&e(name, &format!("{props}230\n-1\n"))));
        assert!(!normal.is_empty(), "{name}");
        assert_eq!(normal.len(), mirrored.len(), "{name}");
        for (original, reflection) in normal.iter().zip(&mirrored) {
            let (Primitive::Segment { a, b, .. }, Primitive::Segment { a: ma, b: mb, .. }) =
                (original, reflection)
            else {
                panic!("expected {name} segments");
            };
            assert_eq!((*ma, *mb), ([-a[0], a[1]], [-b[0], b[1]]), "{name}");
        }
    }
}

#[test]
fn negative_extrusion_mirrors_insert_origin_and_block() {
    let body = e("INSERT", "2\nChair\n10\n30\n20\n4\n230\n-1\n");
    let drawing = doc("", &chair("0"), &body);
    only_segment(&parse_prims(&drawing), [-30.0, 4.0], [-40.0, 4.0]);
}

#[test]
fn tilted_extrusion_projects_both_arbitrary_axes() {
    let props = "10\n4\n20\n5\n10\n8\n20\n10\n";
    let tilted = e("LWPOLYLINE", &format!("{props}210\n0\n220\n3\n230\n4\n"));
    only_segment(&parse_prims(&ascii(&tilted)), [-4.0, -4.0], [-8.0, -8.0]);

    let near_pole = e("LWPOLYLINE", &format!("{props}210\n1\n220\n0\n230\n128\n"));
    let prims = parse_prims(&ascii(&near_pole));
    let [Primitive::Segment { a, b, .. }] = &prims[..] else {
        panic!("expected one segment");
    };
    let projection = 128.0 / 128.0_f64.hypot(1.0);
    assert!((a[0] - 4.0 * projection).abs() < 1e-12);
    assert!((b[0] - 8.0 * projection).abs() < 1e-12);
    assert!((a[1] - 5.0).abs() < 1e-12);
    assert!((b[1] - 10.0).abs() < 1e-12);
}

fn assert_point(actual: [f64; 2], expected: [f64; 2]) {
    assert!(
        actual.into_iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-12),
        "expected {expected:?}, got {actual:?}"
    );
}

#[test]
fn nested_tilted_inserts_project_only_after_composition() {
    for (normal, z, start_y, end_y) in [
        ("220\n1\n230\n0\n", 0, 0.0, 10.0),
        ("220\n0.6\n230\n0.8\n", 0, 0.0, 10.0),
        ("220\n0.6\n230\n0.8\n", -6, -3.6, 6.4),
    ] {
        let blocks = e("BLOCK", "2\nInner\n")
            + &e("LWPOLYLINE", "10\n0\n20\n0\n10\n10\n20\n10\n")
            + &e("ENDBLK", "")
            + &e("BLOCK", "2\nOuter\n")
            + &e("INSERT", &format!("2\nInner\n{normal}"))
            + &e("ENDBLK", "");
        let body = e("INSERT", &format!("2\nOuter\n{normal}30\n{z}\n"));
        let prims = parse_prims(&doc("", &blocks, &body));
        let [Primitive::Segment { a, b, .. }] = &prims[..] else {
            panic!("expected one segment");
        };
        assert_point(*a, [0.0, start_y]);
        assert_point(*b, [10.0, end_y]);
    }
}

#[test]
fn tilted_lwpolyline_applies_ocs_elevation() {
    for (elevation, offset) in [("10", 6.0), ("NaN", 0.0)] {
        let tilted = e(
            "LWPOLYLINE",
            &format!("38\n{elevation}\n10\n4\n20\n5\n10\n8\n20\n10\n220\n3\n230\n4\n"),
        );
        let prims = parse_prims(&ascii(&tilted));
        let [Primitive::Segment { a, b, .. }] = &prims[..] else {
            panic!("expected one segment");
        };
        assert_point(*a, [-4.0, offset - 4.0]);
        assert_point(*b, [-8.0, offset - 8.0]);
    }
}

#[test]
fn tilted_insert_preserves_child_ocs_elevation_until_projection() {
    let blocks = e("BLOCK", "2\nProfile\n")
        + &e("LWPOLYLINE", "38\n10\n10\n4\n20\n5\n10\n8\n20\n10\n220\n3\n230\n4\n")
        + &e("ENDBLK", "");
    let body = e("INSERT", "2\nProfile\n220\n1\n230\n0\n");
    let prims = parse_prims(&doc("", &blocks, &body));
    let [Primitive::Segment { a, b, .. }] = &prims[..] else {
        panic!("expected one segment");
    };
    assert_point(*a, [4.0, 11.0]);
    assert_point(*b, [8.0, 14.0]);
}

#[test]
fn tilted_circle_and_arc_apply_ocs_center_z() {
    for name in ["CIRCLE", "ARC"] {
        for (z, y) in [("10", 2.0), ("inf", -4.0)] {
            let body = e(
                name,
                &format!("10\n4\n20\n5\n30\n{z}\n40\n2\n50\n0\n51\n90\n220\n3\n230\n4\n"),
            );
            let prims = parse_prims(&ascii(&body));
            let Some(Primitive::Segment { a, .. }) = prims.first() else {
                panic!("expected {name} segments");
            };
            assert_point(*a, [-6.0, y]);
        }
    }
}

#[test]
fn tilted_insert_applies_position_base_scale_and_line_z() {
    let blocks = e("BLOCK", "2\nRaised\n30\n3\n")
        + &e("LINE", "10\n0\n20\n0\n30\n5\n11\n10\n21\n5\n31\n7\n")
        + &e("ENDBLK", "");
    for (z, start_y, end_y) in [("10", 8.4, 6.8), ("NaN", 2.4, 0.8)] {
        let body = e("INSERT", &format!("2\nRaised\n30\n{z}\n43\n2\n220\n3\n230\n4\n"));
        let prims = parse_prims(&doc("", &blocks, &body));
        let [Primitive::Segment { a, b, .. }] = &prims[..] else {
            panic!("expected one segment");
        };
        assert_point(*a, [0.0, start_y]);
        assert_point(*b, [-10.0, end_y]);
    }
}
