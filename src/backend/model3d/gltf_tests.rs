use super::*;

fn pack_glb(json: &str, bin: &[u8]) -> Vec<u8> {
    let mut jb = json.as_bytes().to_vec();
    while !jb.len().is_multiple_of(4) {
        jb.push(b' ');
    }
    let mut bb = bin.to_vec();
    while !bb.len().is_multiple_of(4) {
        bb.push(0);
    }
    let total = 12 + 8 + jb.len() + if bb.is_empty() { 0 } else { 8 + bb.len() };
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&0x4654_6C67u32.to_le_bytes());
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(jb.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    out.extend_from_slice(&jb);
    if !bb.is_empty() {
        out.extend_from_slice(&(bb.len() as u32).to_le_bytes());
        out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
        out.extend_from_slice(&bb);
    }
    out
}

fn b64(data: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
        let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            T[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            T[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn unit_tetra_bin() -> (Vec<u8>, usize, usize) {
    // Regular positive-volume tetrahedron in glTF meters (0.1 m = 100 mm).
    let pos: [[f32; 3]; 4] = [
        [0.0, 0.0, 0.0],
        [0.1, 0.0, 0.0],
        [0.0, 0.1, 0.0],
        [0.0, 0.0, 0.1],
    ];
    let idx: [u16; 12] = [0, 2, 1, 0, 1, 3, 1, 2, 3, 2, 0, 3];
    let mut bin = Vec::new();
    for p in pos {
        for v in p {
            bin.extend_from_slice(&v.to_le_bytes());
        }
    }
    let idx_off = bin.len();
    for i in idx {
        bin.extend_from_slice(&i.to_le_bytes());
    }
    (bin, idx_off, 12)
}

#[test]
fn gltf_and_glb_extensions_are_supported_without_embedded_thumb() {
    assert_eq!(supported("helmet.glb"), Some("glb"));
    assert_eq!(supported("SCENE.GLTF"), Some("gltf"));
    assert!(!embedded_thumbnail_supported("helmet.glb"));
    assert!(!embedded_thumbnail_supported("scene.gltf"));
}

#[test]
fn glb_parses_geometry_units_yup_to_zup_and_srgb_material() {
    let (bin, idx_off, idx_count) = unit_tetra_bin();
    let json = format!(
        r#"{{
  "asset": {{"version":"2.0","generator":"flea-test"}},
  "scene": 0,
  "scenes": [{{"nodes":[0]}}],
  "nodes": [{{"name":"Tetra","mesh":0}}],
  "materials": [{{"name":"Cobalt","pbrMetallicRoughness":{{"baseColorFactor":[0.214,0.214,1.0,1.0]}}}}],
  "meshes": [{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1,"material":0}}]}}],
  "buffers": [{{"byteLength":{}}}],
  "bufferViews": [
    {{"buffer":0,"byteOffset":0,"byteLength":{idx_off}}},
    {{"buffer":0,"byteOffset":{idx_off},"byteLength":{}}}
  ],
  "accessors": [
    {{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3"}},
    {{"bufferView":1,"componentType":5123,"count":{idx_count},"type":"SCALAR"}}
  ]
}}"#,
        bin.len(),
        idx_count * 2
    );
    let glb = pack_glb(&json, &bin);
    let model = parse("glb", &glb).expect("valid GLB parses");
    assert_eq!(model.format, "glb");
    assert_eq!(model.triangles.len(), 4);
    assert_eq!(model.objects[0].name, "Tetra");
    assert_eq!(
        model.metadata.get("generator").map(String::as_str),
        Some("flea-test")
    );
    let facts = model.facts(None);
    for d in facts.dimensions_mm {
        assert!((d - 100.0).abs() < 1e-3, "expected 100 mm, got {d}");
    }
    assert_eq!(facts.open_edges, Some(0));
    assert!(facts.volume_cm3.is_some_and(|v| v > 160. && v < 170.));
    let c = model.materials[0].color.expect("material color");
    assert!(c[0] >= 125 && c[0] <= 130 && c[2] == 255 && c[3] == 255);
    // +Y in glTF (vertex 2: [0, 0.1, 0]) maps to +Z (100 mm).
    assert_eq!(model.vertices[2].position, [0., 0., 100.]);
}

#[test]
fn embedded_gltf_supports_strip_fan_colors_sparse_and_quantization() {
    let mut bin = Vec::new();
    // 4 i16 quantized vertices padded to byteStride=8 for TRIANGLE_STRIP quad.
    for v in [[0i16, 0, 0], [10, 0, 0], [0, 10, 0], [10, 10, 0]] {
        for c in v {
            bin.extend_from_slice(&c.to_le_bytes());
        }
        bin.extend_from_slice(&[0u8, 0]);
    }
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let col_off = bin.len();
    for c in [[255u8, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 255]] {
        bin.extend_from_slice(&c);
    }
    let sp_idx_off = bin.len();
    bin.push(3u8);
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let sp_val_off = bin.len();
    for c in [12i16, 12, 0] {
        bin.extend_from_slice(&c.to_le_bytes());
    }
    let uri = format!("data:application/octet-stream;base64,{}", b64(&bin));
    let json = format!(
        r#"{{
  "asset": {{"version":"2.0"}},
  "extensionsRequired": ["KHR_mesh_quantization"],
  "meshes": [{{"name":"Quad","primitives":[
    {{"mode":5,"attributes":{{"POSITION":0,"COLOR_0":1}}}},
    {{"mode":6,"attributes":{{"POSITION":0}}}}
  ]}}],
  "buffers": [{{"byteLength":{},"uri":"{uri}"}}],
  "bufferViews": [
    {{"buffer":0,"byteOffset":0,"byteLength":32,"byteStride":8}},
    {{"buffer":0,"byteOffset":{col_off},"byteLength":12}},
    {{"buffer":0,"byteOffset":{sp_idx_off},"byteLength":1}},
    {{"buffer":0,"byteOffset":{sp_val_off},"byteLength":6}}
  ],
  "accessors": [
    {{"bufferView":0,"componentType":5122,"count":4,"type":"VEC3",
      "sparse":{{"count":1,"indices":{{"bufferView":2,"componentType":5121}},"values":{{"bufferView":3}}}}}},
    {{"bufferView":1,"componentType":5121,"normalized":true,"count":4,"type":"VEC3"}}
  ]
}}"#,
        bin.len()
    );
    let model = parse("gltf", json.as_bytes()).expect("embedded glTF parses");
    assert_eq!(model.triangles.len(), 4); // 2 from strip + 2 from fan
    assert_eq!(model.vertices[0].color, Some([255, 0, 0, 255]));
    // Sparse override moved vertex 3 from (10,10,0) to (12,12,0) -> (0, 12000, 12000).
    assert_eq!(model.vertices[3].position, [0., 12000., 12000.]);
}

#[test]
fn sidecar_bin_loads_exact_match_and_refuses_traversal_or_mismatch() {
    let (bin, idx_off, idx_count) = unit_tetra_bin();
    let make = |uri: &str| {
        format!(
            r#"{{
  "asset": {{"version":"2.0"}},
  "meshes": [{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1}}]}}],
  "buffers": [{{"byteLength":{},"uri":"{uri}"}}],
  "bufferViews": [
    {{"buffer":0,"byteOffset":0,"byteLength":{idx_off}}},
    {{"buffer":0,"byteOffset":{idx_off},"byteLength":{}}}
  ],
  "accessors": [
    {{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3"}},
    {{"bufferView":1,"componentType":5123,"count":{idx_count},"type":"SCALAR"}}
  ]
}}"#,
            bin.len(),
            idx_count * 2
        )
    };
    let ok = parse_classified_with_sidecar(
        "gltf",
        make("scene.bin").as_bytes(),
        Some(("scene.bin", &bin)),
    )
    .expect("exact-stem sidecar parses");
    assert_eq!(ok.triangles.len(), 4);
    assert!(parse_classified_with_sidecar("gltf", make("scene.bin").as_bytes(), None).is_err());
    assert!(parse_classified_with_sidecar(
        "gltf",
        make("other.bin").as_bytes(),
        Some(("scene.bin", &bin))
    )
    .is_err());
    assert!(parse_classified_with_sidecar(
        "gltf",
        make("../scene.bin").as_bytes(),
        Some(("scene.bin", &bin))
    )
    .is_err());
}

#[test]
fn mirrored_node_flips_winding_and_refuses_draco_cycles_and_gltf1() {
    let (bin, idx_off, idx_count) = unit_tetra_bin();
    let mirrored = format!(
        r#"{{
  "asset": {{"version":"2.0"}},
  "scenes": [{{"nodes":[0]}}],
  "nodes": [
    {{"translation":[0.1,0,0],"children":[1]}},
    {{"scale":[-1,1,1],"mesh":0}}
  ],
  "meshes": [{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1}}]}}],
  "buffers": [{{"byteLength":{}}}],
  "bufferViews": [
    {{"buffer":0,"byteOffset":0,"byteLength":{idx_off}}},
    {{"buffer":0,"byteOffset":{idx_off},"byteLength":{}}}
  ],
  "accessors": [
    {{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3"}},
    {{"bufferView":1,"componentType":5123,"count":{idx_count},"type":"SCALAR"}}
  ]
}}"#,
        bin.len(),
        idx_count * 2
    );
    let m = parse("glb", &pack_glb(&mirrored, &bin)).expect("mirrored node parses");
    let facts = m.facts(None);
    assert_eq!(facts.open_edges, Some(0));
    assert!(facts.volume_cm3.is_some_and(|v| v > 160.));

    let draco =
        r#"{"asset":{"version":"2.0"},"extensionsRequired":["KHR_draco_mesh_compression"]}"#;
    assert!(parse("gltf", draco.as_bytes()).is_err());

    let v1 = r#"{"asset":{"version":"1.0"}}"#;
    assert!(parse("gltf", v1.as_bytes()).is_err());

    let cyclic = r#"{"asset":{"version":"2.0"},"scenes":[{"nodes":[0]}],"nodes":[{"children":[1]},{"children":[0]}]}"#;
    assert!(parse("gltf", cyclic.as_bytes()).is_err());
}
