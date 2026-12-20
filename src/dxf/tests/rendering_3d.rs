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
fn tilted_insert_keeps_mixed_children_aligned_at_the_raised_base() {
    let corners = "10\n0\n30\n5\n11\n1\n31\n5\n12\n2\n32\n5\n13\n3\n33\n5\n";
    let vertices = e("VERTEX", "10\n0\n30\n5\n")
        + &e("VERTEX", "10\n10\n30\n5\n")
        + &e("SEQEND", "");
    for (kind, extra) in [
        ("SOLID", e("SOLID", corners)),
        ("3DFACE", e("3DFACE", corners)),
        ("ELLIPSE", e("ELLIPSE", "10\n2\n30\n5\n11\n-2\n40\n0.5\n")),
        ("POLYLINE 2D", e("POLYLINE", "") + &vertices),
        ("POLYLINE 3D", e("POLYLINE", "70\n8\n230\n-1\n") + &vertices),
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
