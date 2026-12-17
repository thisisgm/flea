//! Scene graph traversal, node transforms, and mesh primitive triangulation for glTF 2.0.
// Sample input: scenes/nodes/meshes JSON referencing validated BufferView and Accessor tables.
use super::amf::{compose, transformed};
use super::gltf::linear_rgba_to_srgb;
use super::gltf_data::{
    f64_val, read_colors, read_indices, read_positions, usize_field, Accessor, BufferView,
};
use super::limits::{MAX_COMPONENT_DEPTH, MAX_COMPONENT_EXPANSIONS, MAX_NAME_BYTES};
use super::{Model, Result, Transform, IDENTITY, MAX_TRIANGLES};
use crate::jsondoc::Json;

const MAX_NODES: usize = 16_384;
const MAX_INDEX_WORK: usize = MAX_TRIANGLES * 4;
const MODE_TRIANGLES: usize = 4;
const MODE_TRIANGLE_STRIP: usize = 5;
const MODE_TRIANGLE_FAN: usize = 6;
const AFFINE_EPS: f64 = 1e-4;
const QUAT_LEN_EPS: f64 = 1e-12;
const DEFAULT_FACTOR: [f32; 4] = [1., 1., 1., 1.];

// Proper rotation (det = +1) mapping glTF Y-up metres to Flea Z-up millimetres.
const GLTF_TO_FLEA: Transform = [
    0., 1000., 0., // +X -> +Y (1000 mm/m)
    0., 0., 1000., // +Y -> +Z
    1000., 0., 0., // +Z -> +X
    0., 0., 0.,
];

pub(super) struct SceneCtx<'a> {
    pub(super) root: &'a Json,
    pub(super) views: &'a [BufferView],
    pub(super) accessors: &'a [Accessor],
    pub(super) buffers: &'a [Vec<u8>],
    pub(super) materials: &'a [(u32, [f32; 4])],
}

struct WalkState {
    active: Vec<usize>,
    expansions: usize,
    index_work: usize,
}

// Sample input: {"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0,"translation":[0,0.1,0]}],"meshes":[...]}
pub(super) fn walk_scene(ctx: &SceneCtx, model: &mut Model) -> Result<()> {
    let mut state = WalkState {
        active: Vec::new(),
        expansions: 0,
        index_work: 0,
    };
    let nodes = ctx.root.get("nodes").and_then(Json::as_array);
    if let Some(nodes) = nodes {
        if nodes.len() > MAX_NODES {
            return Err("too many glTF nodes".into());
        }
        let roots = scene_roots(ctx.root, nodes)?;
        for idx in roots {
            visit_node(ctx, nodes, idx, GLTF_TO_FLEA, &mut state, model)?;
        }
        return Ok(());
    }
    if let Some(meshes) = ctx.root.get("meshes").and_then(Json::as_array) {
        for i in 0..meshes.len() {
            add_mesh(ctx, i, GLTF_TO_FLEA, None, &mut state.index_work, model)?;
        }
    }
    Ok(())
}

fn scene_roots(root: &Json, nodes: &[Json]) -> Result<Vec<usize>> {
    if let Some(scenes) = root.get("scenes").and_then(Json::as_array) {
        if !scenes.is_empty() {
            let pick = usize_field(root, "scene")?.unwrap_or(0);
            let scene = scenes.get(pick).ok_or("glTF default scene out of range")?;
            let Some(list) = scene.get("nodes").and_then(Json::as_array) else {
                return Ok(Vec::new());
            };
            let mut out = Vec::with_capacity(list.len());
            for item in list {
                let n = item.as_f64().ok_or("invalid glTF scene node index")?;
                if !n.is_finite() || n < 0. || n.fract() != 0. || (n as usize) >= nodes.len() {
                    return Err("glTF scene node index out of range".into());
                }
                out.push(n as usize);
            }
            return Ok(out);
        }
    }
    let mut is_child = vec![false; nodes.len()];
    for node in nodes {
        if let Some(children) = node.get("children").and_then(Json::as_array) {
            for c in children {
                let idx = c.as_f64().ok_or("invalid glTF child index")?;
                if idx.is_finite() && idx >= 0. && idx.fract() == 0. && (idx as usize) < nodes.len()
                {
                    is_child[idx as usize] = true;
                }
            }
        }
    }
    Ok((0..nodes.len()).filter(|&i| !is_child[i]).collect())
}

fn visit_node(
    ctx: &SceneCtx,
    nodes: &[Json],
    idx: usize,
    parent: Transform,
    state: &mut WalkState,
    model: &mut Model,
) -> Result<()> {
    if state.active.len() >= MAX_COMPONENT_DEPTH || state.active.contains(&idx) {
        return Err("cyclic or excessive glTF node hierarchy".into());
    }
    if state.expansions >= MAX_COMPONENT_EXPANSIONS {
        return Err("excessive glTF node expansions".into());
    }
    state.expansions += 1;
    let node = nodes.get(idx).ok_or("glTF node index out of range")?;
    let world = compose(parent, node_transform(node)?);
    state.active.push(idx);
    if let Some(mesh_idx) = usize_field(node, "mesh")? {
        let name = node.get("name").and_then(Json::as_str);
        add_mesh(ctx, mesh_idx, world, name, &mut state.index_work, model)?;
    }
    if let Some(children) = node.get("children").and_then(Json::as_array) {
        for c in children {
            let n = c.as_f64().ok_or("invalid glTF child index")?;
            if !n.is_finite() || n < 0. || n.fract() != 0. || (n as usize) >= nodes.len() {
                return Err("glTF child node index out of range".into());
            }
            visit_node(ctx, nodes, n as usize, world, state, model)?;
        }
    }
    state.active.pop();
    Ok(())
}

// Sample input: {"translation":[0.1,0,0],"rotation":[0,0,0,1],"scale":[1,1,1]} or {"matrix":[1,0,...,1]}.
fn node_transform(node: &Json) -> Result<Transform> {
    if let Some(mat) = node.get("matrix").and_then(Json::as_array) {
        if mat.len() != 16 {
            return Err("glTF node matrix must have 16 values".into());
        }
        let mut m = [0f64; 16];
        for (slot, item) in m.iter_mut().zip(mat) {
            *slot = f64_val(item)?;
        }
        if m[3].abs() > AFFINE_EPS
            || m[7].abs() > AFFINE_EPS
            || m[11].abs() > AFFINE_EPS
            || (m[15] - 1.).abs() > AFFINE_EPS
        {
            return Err("non-affine glTF node matrix".into());
        }
        return Ok([
            m[0], m[1], m[2], m[4], m[5], m[6], m[8], m[9], m[10], m[12], m[13], m[14],
        ]);
    }
    let t = vec3_field(node, "translation", [0., 0., 0.])?;
    let s = vec3_field(node, "scale", [1., 1., 1.])?;
    let q = quat_field(node, "rotation")?;
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    let (xx, yy, zz) = (x * x, y * y, z * z);
    let (xy, xz, yz) = (x * y, x * z, y * z);
    let (wx, wy, wz) = (w * x, w * y, w * z);
    Ok([
        (1. - 2. * (yy + zz)) * s[0],
        (2. * (xy + wz)) * s[0],
        (2. * (xz - wy)) * s[0],
        (2. * (xy - wz)) * s[1],
        (1. - 2. * (xx + zz)) * s[1],
        (2. * (yz + wx)) * s[1],
        (2. * (xz + wy)) * s[2],
        (2. * (yz - wx)) * s[2],
        (1. - 2. * (xx + yy)) * s[2],
        t[0],
        t[1],
        t[2],
    ])
}

fn vec3_field(node: &Json, key: &str, default: [f64; 3]) -> Result<[f64; 3]> {
    let Some(val) = node.get(key) else {
        return Ok(default);
    };
    let arr = val.as_array().ok_or("invalid glTF vec3")?;
    if arr.len() != 3 {
        return Err("glTF vec3 must have 3 values".into());
    }
    Ok([f64_val(&arr[0])?, f64_val(&arr[1])?, f64_val(&arr[2])?])
}

fn quat_field(node: &Json, key: &str) -> Result<[f64; 4]> {
    let Some(val) = node.get(key) else {
        return Ok([0., 0., 0., 1.]);
    };
    let arr = val.as_array().ok_or("invalid glTF rotation")?;
    if arr.len() != 4 {
        return Err("glTF rotation must have 4 values".into());
    }
    let q = [
        f64_val(&arr[0])?,
        f64_val(&arr[1])?,
        f64_val(&arr[2])?,
        f64_val(&arr[3])?,
    ];
    let len = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if !len.is_finite() || len <= QUAT_LEN_EPS {
        return Ok([0., 0., 0., 1.]);
    }
    Ok([q[0] / len, q[1] / len, q[2] / len, q[3] / len])
}

fn det3(m: Transform) -> f64 {
    m[0] * (m[4] * m[8] - m[5] * m[7]) - m[3] * (m[1] * m[8] - m[2] * m[7])
        + m[6] * (m[1] * m[5] - m[2] * m[4])
}

fn add_mesh(
    ctx: &SceneCtx,
    mesh_idx: usize,
    world: Transform,
    node_name: Option<&str>,
    index_work: &mut usize,
    model: &mut Model,
) -> Result<()> {
    let meshes = ctx
        .root
        .get("meshes")
        .and_then(Json::as_array)
        .ok_or("glTF missing meshes array")?;
    let mesh = meshes.get(mesh_idx).ok_or("glTF mesh index out of range")?;
    let Some(prims) = mesh.get("primitives").and_then(Json::as_array) else {
        return Ok(());
    };
    let first = model.triangles.len();
    let flip = det3(world) < 0.;
    for prim in prims {
        let has_draco = prim
            .get("extensions")
            .and_then(|e| e.get("KHR_draco_mesh_compression"))
            .is_some();
        let mode = usize_field(prim, "mode")?.unwrap_or(MODE_TRIANGLES);
        if !matches!(mode, MODE_TRIANGLES..=MODE_TRIANGLE_FAN) {
            continue;
        }
        let attrs = prim
            .get("attributes")
            .ok_or("glTF primitive missing attributes")?;
        let Some(pos_idx) = usize_field(attrs, "POSITION")? else {
            if has_draco {
                return Err("Draco-compressed glTF meshes are not supported".into());
            }
            continue;
        };
        let pos_acc = ctx
            .accessors
            .get(pos_idx)
            .ok_or("glTF POSITION accessor out of range")?;
        if has_draco && pos_acc.view.is_none() && pos_acc.sparse.is_none() {
            return Err("Draco-compressed glTF meshes are not supported".into());
        }
        let positions = read_positions(pos_acc, ctx.views, ctx.buffers)?;
        let colors = match usize_field(attrs, "COLOR_0")? {
            Some(c_idx) => {
                let c_acc = ctx
                    .accessors
                    .get(c_idx)
                    .ok_or("glTF COLOR_0 accessor out of range")?;
                if c_acc.count != positions.len() {
                    return Err("glTF COLOR_0 count mismatch".into());
                }
                Some(read_colors(c_acc, ctx.views, ctx.buffers)?)
            }
            None => None,
        };
        let mat_entry = match usize_field(prim, "material")? {
            Some(mi) => Some(*ctx.materials.get(mi).ok_or("glTF material out of range")?),
            None => None,
        };
        let mat = mat_entry.map(|(id, _)| id);
        let mat_factor = mat_entry.map(|(_, f)| f).unwrap_or(DEFAULT_FACTOR);
        let mat_srgb = mat.and_then(|id| model.materials[id as usize].color);
        let mut verts = Vec::with_capacity(positions.len());
        for (i, pos) in positions.into_iter().enumerate() {
            let v_color = match &colors {
                Some(c) => Some(linear_rgba_to_srgb([
                    c[i][0] * mat_factor[0],
                    c[i][1] * mat_factor[1],
                    c[i][2] * mat_factor[2],
                    c[i][3] * mat_factor[3],
                ])),
                None => mat_srgb,
            };
            verts.push(model.vertex(transformed(pos, world), v_color)?);
        }
        let indices: Vec<u32> = match usize_field(prim, "indices")? {
            Some(i_idx) => {
                let i_acc = ctx
                    .accessors
                    .get(i_idx)
                    .ok_or("glTF indices accessor out of range")?;
                if has_draco && i_acc.view.is_none() && i_acc.sparse.is_none() {
                    return Err("Draco-compressed glTF meshes are not supported".into());
                }
                charge_index_work(index_work, i_acc.count)?;
                read_indices(i_acc, ctx.views, ctx.buffers)?
            }
            None => {
                charge_index_work(index_work, verts.len())?;
                (0..verts.len() as u32).collect()
            }
        };
        emit_triangles(model, &verts, &indices, mode, flip, mat)?;
    }
    if model.triangles.len() > first {
        let name = node_name
            .or_else(|| mesh.get("name").and_then(Json::as_str))
            .filter(|s| !s.is_empty() && s.len() <= MAX_NAME_BYTES)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Mesh {}", mesh_idx + 1));
        model.object(&name, 0, first, IDENTITY)?;
    }
    Ok(())
}

fn charge_index_work(used: &mut usize, count: usize) -> Result<()> {
    *used = used.saturating_add(count);
    if *used > MAX_INDEX_WORK {
        return Err("glTF index work exceeds its bound".into());
    }
    Ok(())
}

fn emit_triangles(
    model: &mut Model,
    verts: &[u32],
    indices: &[u32],
    mode: usize,
    flip: bool,
    material: Option<u32>,
) -> Result<()> {
    let map = |i: u32| -> Result<u32> {
        verts
            .get(i as usize)
            .copied()
            .ok_or_else(|| "glTF primitive index out of range".into())
    };
    let mut push = |a: u32, b: u32, c: u32| -> Result<()> {
        let tri = if flip { [a, c, b] } else { [a, b, c] };
        if tri[0] == tri[1] || tri[1] == tri[2] || tri[0] == tri[2] {
            return Ok(());
        }
        let colors = tri.map(|v| model.vertices[v as usize].color);
        model.triangle(tri, colors, material)
    };
    match mode {
        MODE_TRIANGLES => {
            for &[a, b, c] in indices.as_chunks::<3>().0 {
                push(map(a)?, map(b)?, map(c)?)?;
            }
        }
        MODE_TRIANGLE_STRIP => {
            for i in 2..indices.len() {
                let (a, b, c) = if i % 2 == 0 {
                    (indices[i - 2], indices[i - 1], indices[i])
                } else {
                    (indices[i - 1], indices[i - 2], indices[i])
                };
                push(map(a)?, map(b)?, map(c)?)?;
            }
        }
        MODE_TRIANGLE_FAN => {
            for i in 2..indices.len() {
                push(map(indices[0])?, map(indices[i - 1])?, map(indices[i])?)?;
            }
        }
        _ => {}
    }
    Ok(())
}
