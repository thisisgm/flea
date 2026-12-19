use super::*;

fn with_geometry_limit(format: &str, source: &[u8], limit: usize) -> Result<Model> {
    let mut model = Builder::thumbnail(format, false);
    model.max_triangles = limit;
    model.max_segments = limit;
    parse_inner(format, source, None, &mut xml::Budget::new(), model)
}

#[test]
fn triangle_and_segment_limits_match_the_final_primitive_count() {
    let face = b"facet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\n";
    let stl = [b"solid part\n".as_slice(), face, face, b"endsolid part\n"].concat();
    let obj = b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1 2 3 4\n";
    for (format, input) in [("stl", stl.as_slice()), ("obj", obj)] {
        assert_eq!(
            with_geometry_limit(format, input, 2)
                .unwrap()
                .triangles
                .len(),
            2
        );
        assert!(with_geometry_limit(format, input, 1)
            .unwrap_err()
            .contains("triangle count"));
    }
    let gcode = b"M83\nG1 X1 E1\nG1 Y1 E1\n";
    assert_eq!(
        with_geometry_limit("gcode", gcode, 2)
            .unwrap()
            .segments
            .len(),
        2
    );
    assert!(with_geometry_limit("gcode", gcode, 1).is_err());
}

#[test]
fn bgcode_counts_expanded_bytes_across_blocks_before_allocating() {
    let mut bytes = b"GCDE\x01\0\0\0\0\0".to_vec();
    for _ in 0..2 {
        bytes.extend([0, 0, 0, 0]);
        bytes.extend(16u32.to_le_bytes());
        bytes.extend([0, 0]);
        bytes.extend([b'x'; 16]);
    }
    let mut model = Builder::thumbnail("bgcode", false);
    model.max_expanded = 31;
    let error = parse_inner("bgcode", &bytes, None, &mut xml::Budget::new(), model).unwrap_err();
    assert!(error.contains("expansion exceeds its bound"), "{error}");
}
