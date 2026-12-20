use super::{assert_point, doc, e, entities, geometry, parse_prims, Primitive};
use crate::dxf::DxfError;

fn assert_flatten_work_limit(blocks: &str, instances: &str) {
    let body = e("CIRCLE", "40\n1\n") + instances;
    let parsed = entities::parse_document(&doc("", blocks, &body)).unwrap();
    let (result, attempts) = geometry::flatten_attempts(&parsed, 3840);
    assert_eq!(attempts, 1);
    assert_eq!(result.err(), Some(DxfError::LimitExceeded));
}

#[test]
fn zero_chord_bulges_charge_work_before_early_return() {
    let vertices = "10\n0\n20\n0\n42\n1\n".repeat(500);
    let blocks = e("BLOCK", "2\nZeroChord\n")
        + &e("LWPOLYLINE", &format!("70\n1\n{vertices}"))
        + &e("ENDBLK", "")
        + &e("BLOCK", "2\nGrid\n")
        + &e("INSERT", "2\nZeroChord\n70\n1024\n")
        + &e("ENDBLK", "");
    assert_flatten_work_limit(&blocks, &e("INSERT", "2\nGrid\n70\n4\n"));
}

#[test]
fn non_finite_segments_charge_work_before_being_dropped() {
    let line = e("LINE", "10\nNaN\n20\n0\n11\n10\n21\n0\n");
    let blocks = e("BLOCK", "2\nBadLine\n") + &line.repeat(1000) + &e("ENDBLK", "");
    assert_flatten_work_limit(&blocks, &e("INSERT", "2\nBadLine\n70\n1024\n"));
}

#[test]
fn sparse_spline_knot_scans_charge_work_across_nested_inserts() {
    let props = "71\n1\n".to_owned()
        + &"40\n0\n".repeat(4094)
        + "40\n1\n40\n1\n"
        + &"10\n0\n".repeat(4093)
        + "10\n1\n";
    let blocks = e("BLOCK", "2\nSparse\n")
        + &e("SPLINE", &props)
        + &e("ENDBLK", "")
        + &e("BLOCK", "2\nGrid\n")
        + &e("INSERT", "2\nSparse\n70\n1024\n")
        + &e("ENDBLK", "");
    let single = parse_prims(&doc("", &blocks, &e("INSERT", "2\nSparse\n")));
    assert!(matches!(single.as_slice(), [Primitive::Segment { .. }]));
    assert_flatten_work_limit(&blocks, &e("INSERT", "2\nGrid\n70\n4\n"));
}

#[test]
fn tilted_insert_keeps_mixed_children_aligned_at_the_raised_base() {
    let corners = "10\n0\n30\n5\n11\n1\n31\n5\n12\n2\n32\n5\n13\n3\n33\n5\n";
    let vertices = e("VERTEX", "10\n0\n30\n5\n")
        + &e("VERTEX", "10\n10\n30\n5\n")
        + &e("SEQEND", "");
    let raised_polyline = e("POLYLINE", "30\n5\n")
        + &e("VERTEX", "10\n0\n30\n0\n")
        + &e("VERTEX", "10\n10\n30\n0\n")
        + &e("SEQEND", "");
    for (kind, extra) in [
        ("SOLID", e("SOLID", corners)),
        ("3DFACE", e("3DFACE", corners)),
        ("ELLIPSE", e("ELLIPSE", "10\n2\n30\n5\n11\n-2\n40\n0.5\n")),
        ("POLYLINE 2D", e("POLYLINE", "") + &vertices),
        ("POLYLINE 2D with header elevation", raised_polyline),
        ("POLYLINE 3D", e("POLYLINE", "70\n8\n30\n9\n230\n-1\n") + &vertices),
        ("SPLINE control points", e(
            "SPLINE",
            "71\n1\n40\n0\n40\n0\n40\n1\n40\n1\n10\n0\n30\n5\n10\n10\n30\n5\n",
        )),
        ("SPLINE fit points", e("SPLINE", "11\n0\n31\n5\n11\n10\n31\n5\n")),
    ] {
        let blocks = e("BLOCK", "2\nRaised\n30\n5\n")
            + &e("POINT", "10\n0\n20\n0\n30\n5\n")
            + &e("LINE", "10\n0\n20\n0\n30\n5\n11\n10\n21\n0\n31\n5\n")
            + &extra
            + &e("ENDBLK", "");
        let body = e("INSERT", "2\nRaised\n220\n0.6\n230\n0.8\n");
        let prims = parse_prims(&doc("", &blocks, &body));
        let [Primitive::Dot { p, .. }, Primitive::Segment { a, b, .. }, child, ..] = &prims[..]
        else {
            panic!("expected a point, line and {kind}");
        };
        assert_point(*p, [0.0, 0.0]);
        assert_point(*a, *p);
        assert_point(*b, [-10.0, 0.0]);
        let start = match child {
            Primitive::Segment { a, .. } => *a,
            Primitive::Tri { p, .. } => p[0],
            _ => panic!("expected geometry for {kind}"),
        };
        assert_point(start, *p);
        if kind != "ELLIPSE" {
            for prim in &prims[2..] {
                match prim {
                    Primitive::Segment { a, b, .. } => {
                        assert_point(*a, [a[0], 0.0]);
                        assert_point(*b, [b[0], 0.0]);
                    }
                    Primitive::Tri { p, .. } => {
                        for &corner in p {
                            assert_point(corner, [corner[0], 0.0]);
                        }
                    }
                    _ => panic!("expected geometry for {kind}"),
                }
            }
        }
    }
}

#[test]
fn tilted_insert_composes_extrusion_for_solid_and_trace() {
    for (kind, x, z) in [("SOLID", 1, -5), ("TRACE", 1, -5), ("3DFACE", -1, 5)] {
        let corners = format!(
            "10\n{x}\n30\n{z}\n11\n0\n31\n{z}\n12\n0\n22\n1\n32\n{z}\n13\n{x}\n23\n1\n33\n{z}\n230\n-1\n"
        );
        let blocks = e("BLOCK", "2\nRaised\n30\n5\n")
            + &e("POINT", "10\n-1\n30\n5\n")
            + &e(kind, &corners)
            + &e("ENDBLK", "");
        let body = e("INSERT", "2\nRaised\n220\n0.6\n230\n0.8\n");
        let prims = parse_prims(&doc("", &blocks, &body));
        let [Primitive::Dot { p, .. }, Primitive::Tri { p: triangle, .. }, ..] = &prims[..]
        else {
            panic!("expected a point and triangle for {kind}");
        };
        assert_point(*p, [1.0, 0.0]);
        assert_point(triangle[0], *p);
    }
}

#[test]
fn ellipse_uses_3d_major_axis_and_extrusion_for_the_minor_axis() {
    let props = concat!(
        "10\n1\n20\n2\n30\n5\n11\n0\n21\n4\n31\n-3\n",
        "40\n0.5\n42\n1.5707963267948966\n220\n0.6\n230\n0.8\n",
    );
    let blocks = e("BLOCK", "2\nRaised\n30\n5\n")
        + &e("ELLIPSE", props)
        + &e("ENDBLK", "");
    let body = e("INSERT", "2\nRaised\n220\n0.6\n230\n0.8\n");
    let prims = parse_prims(&doc("", &blocks, &body));
    let (Some(Primitive::Segment { a, .. }), Some(Primitive::Segment { b, .. })) =
        (prims.first(), prims.last())
    else {
        panic!("expected ellipse segments");
    };
    assert_point(*a, [-1.0, -6.6]);
    assert_point(*b, [1.5, -1.6]);
}

#[test]
fn long_inherited_insert_layer_resolves_once_and_preserves_color() {
    let long_layer = "L".repeat(16_384);
    let tables = e("TABLE", "2\nLAYER\n")
        + &e("LAYER", &format!("2\n{long_layer}\n62\n1\n"))
        + &e("ENDTAB", "");
    let blocks = e("BLOCK", "2\nP\n")
        + &e("CIRCLE", "40\n0\n").repeat(40)
        + &e("POINT", "10\n0\n20\n0\n")
        + &e("ENDBLK", "")
        + &e("BLOCK", "2\nG\n")
        + &e("INSERT", "2\nP\n70\n32\n71\n32\n").repeat(4)
        + &e("ENDBLK", "");
    let body = e("INSERT", &format!("2\nG\n8\n{long_layer}\n"));
    let parsed = entities::parse_document(&doc(&tables, &blocks, &body)).unwrap();
    let (prims, attempts) = geometry::flatten_attempts(&parsed, 256);
    assert_eq!(attempts, 1);
    let prims = prims.unwrap();
    assert_eq!(prims.len(), 4 * 1024);
    assert!(matches!(
        prims[0],
        Primitive::Dot { ink: crate::dxf::color::Ink::Aci(1), .. }
    ));
}

#[test]
fn long_child_layer_and_block_names_charge_expanded_work() {
    let long_name = "N".repeat(16_384);
    let tables = e("TABLE", "2\nLAYER\n")
        + &e("LAYER", &format!("2\n{long_name}\n62\n1\n"))
        + &e("ENDTAB", "");
    let child_blocks = e("BLOCK", "2\nP\n")
        + &e("CIRCLE", &format!("8\n{long_name}\n40\n0\n")).repeat(20)
        + &e("ENDBLK", "");
    let parsed = entities::parse_document(&doc(
        &tables,
        &child_blocks,
        &e("INSERT", "2\nP\n70\n512\n"),
    ))
    .unwrap();
    let (res, attempts) = geometry::flatten_attempts(&parsed, 256);
    assert_eq!(attempts, 1);
    assert_eq!(res.err(), Some(DxfError::LimitExceeded));

    let long_blocks = e("BLOCK", &format!("2\n{long_name}\n"))
        + &e("CIRCLE", "40\n0\n")
        + &e("ENDBLK", "")
        + &e("BLOCK", "2\nOuter\n")
        + &e("INSERT", &format!("2\n{long_name}\n")).repeat(20)
        + &e("ENDBLK", "");
    assert_flatten_work_limit(&long_blocks, &e("INSERT", "2\nOuter\n70\n512\n"));
}

#[test]
fn distinct_truecolors_hit_the_raster_ink_budget() {
    use crate::dxf::{
        bounds::{Bounds, View},
        color::Ink,
        raster, CanvasStyle, ChannelOrder,
    };
    let view = View::fit(
        &Bounds {
            min_x: 0.0,
            min_y: 0.0,
            max_x: 10.0,
            max_y: 10.0,
        },
        16,
        16,
    );
    let small: Vec<Primitive> = (0u32..8)
        .map(|i| Primitive::Dot {
            p: [1.0, 1.0],
            ink: Ink::TrueColor(i),
        })
        .collect();
    assert!(raster::render(
        &small,
        &view,
        16,
        16,
        CanvasStyle::DarkCad,
        ChannelOrder::Rgba
    )
    .is_ok());
    let prims: Vec<Primitive> = (0u32..63_000)
        .map(|i| Primitive::Dot {
            p: [1.0, 1.0],
            ink: Ink::TrueColor(i),
        })
        .collect();
    let err = raster::render(
        &prims,
        &view,
        16,
        16,
        CanvasStyle::DarkCad,
        ChannelOrder::Rgba,
    )
    .unwrap_err();
    assert_eq!(err, DxfError::LimitExceeded);
}
