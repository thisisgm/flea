//! Bounded glTF 2.0 and GLB container, buffer, and material loader.
// Sample input: GLB header (magic "glTF", version 2, JSON chunk + optional BIN chunk) or .gltf UTF-8 JSON.
use super::gltf_data::{f64_val, parse_accessors, parse_views, usize_field, MAX_BUFFERS};
use super::gltf_scene::{walk_scene, SceneCtx};
use super::limits::MAX_NAME_BYTES;
use super::ModelExt;
use super::{codecs, zip, Builder, Color, Material, Model, Result, Sidecar, MAX_OBJECTS};
use crate::jsondoc::{self, Json};

const GLB_MAGIC: u32 = 0x4654_6C67; // "glTF"
const GLB_VERSION: u32 = 2;
const GLB_HEADER_BYTES: usize = 12;
const GLB_CHUNK_HEADER_BYTES: usize = 8;
const GLB_MIN_BYTES: usize = GLB_HEADER_BYTES + GLB_CHUNK_HEADER_BYTES;
const GLB_CHUNK_ALIGN: usize = 4;
const CHUNK_JSON: u32 = 0x4E4F_534A; // "JSON"
const CHUNK_BIN: u32 = 0x004E_4942; // "BIN\0"
const MAX_JSON_DEPTH: usize = 64;
const MAX_JSON_TOKENS: usize = 2_000_000;
const MAX_JSON_STRUCT_BYTES: usize = 32 * 1024 * 1024;
const DEFAULT_BASE_COLOR: [f32; 4] = [1., 1., 1., 1.];
const SRGB_LINEAR_CUTOFF: f32 = 0.003_130_8;
const SRGB_LINEAR_SCALE: f32 = 12.92;
const SRGB_GAMMA: f32 = 2.4;
const SRGB_OFFSET: f32 = 0.055;

pub(super) fn linear_rgba_to_srgb(c: [f32; 4]) -> Color {
    let ch = |linear: f32| {
        let v = linear.clamp(0., 1.);
        let s = if v <= SRGB_LINEAR_CUTOFF {
            SRGB_LINEAR_SCALE * v
        } else {
            (1. + SRGB_OFFSET) * v.powf(1. / SRGB_GAMMA) - SRGB_OFFSET
        };
        (s.clamp(0., 1.) * f32::from(u8::MAX)).round() as u8
    };
    [
        ch(c[0]),
        ch(c[1]),
        ch(c[2]),
        (c[3].clamp(0., 1.) * f32::from(u8::MAX)).round() as u8,
    ]
}

// Sample input: format="glb", bytes=GLB binary, or format="gltf", bytes=UTF-8 JSON with optional Sidecar.
pub(super) fn parse(
    format: &str,
    bytes: &[u8],
    sidecar: Option<Sidecar<'_>>,
    model: &mut Builder,
) -> Result<()> {
    let (json_bytes, glb_bin) = if format == "glb" {
        unpack_glb(bytes)?
    } else {
        (bytes, None)
    };
    check_json_budget(json_bytes)?;
    let root = jsondoc::parse(super::text(json_bytes)?)?;
    validate_header(&root, model)?;
    let buffers = load_buffers(&root, glb_bin, sidecar, model.max_expanded)?;
    let buf_lens: Vec<usize> = buffers.iter().map(Vec::len).collect();
    let views = parse_views(&root, &buf_lens)?;
    let accessors = parse_accessors(&root, &views)?;
    let materials = load_materials(&root, model)?;
    let ctx = SceneCtx {
        root: &root,
        views: &views,
        accessors: &accessors,
        buffers: &buffers,
        materials: &materials,
    };
    walk_scene(&ctx, model)
}

// Pre-scans JSON in O(n) before jsondoc (strings count as 1 token); sample: {"asset":{"version":"2.0"}}.
pub(super) fn check_json_budget(bytes: &[u8]) -> Result<()> {
    let (mut i, mut depth, mut tokens, mut struct_bytes) = (0usize, 0usize, 0usize, 0usize);
    let mut in_atom = false;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' {
            in_atom = false;
            tokens += 1;
            if tokens > MAX_JSON_TOKENS {
                return Err("glTF JSON token count exceeds its bound".into());
            }
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i = i.saturating_add(2);
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        struct_bytes += 1;
        if struct_bytes > MAX_JSON_STRUCT_BYTES {
            return Err("glTF JSON structure exceeds its bound".into());
        }
        match b {
            b'{' | b'[' => {
                in_atom = false;
                depth += 1;
                tokens += 1;
                if depth > MAX_JSON_DEPTH {
                    return Err("glTF JSON nesting exceeds its bound".into());
                }
            }
            b'}' | b']' => {
                in_atom = false;
                depth = depth.saturating_sub(1);
            }
            b',' | b':' | b' ' | b'\t' | b'\r' | b'\n' => {
                in_atom = false;
            }
            _ => {
                if !in_atom {
                    in_atom = true;
                    tokens += 1;
                }
            }
        }
        if tokens > MAX_JSON_TOKENS {
            return Err("glTF JSON token count exceeds its bound".into());
        }
        i += 1;
    }
    Ok(())
}

// Sample input: 12-byte GLB header ("glTF", version=2, totalLen) followed by 4-byte-aligned JSON and BIN chunks.
fn unpack_glb(bytes: &[u8]) -> Result<(&[u8], Option<&[u8]>)> {
    if bytes.len() < GLB_MIN_BYTES {
        return Err("truncated GLB header".into());
    }
    if zip::u32_at(bytes, 0)? != GLB_MAGIC {
        return Err("invalid GLB magic".into());
    }
    if zip::u32_at(bytes, 4)? != GLB_VERSION {
        return Err("unsupported GLB version".into());
    }
    let total = zip::u32_at(bytes, 8)? as usize;
    if total < GLB_MIN_BYTES || total > bytes.len() {
        return Err("invalid GLB length".into());
    }
    let slice = &bytes[..total];
    let mut at = GLB_HEADER_BYTES;
    let mut json_chunk = None;
    let mut bin_chunk = None;
    while at < slice.len() {
        if at + GLB_CHUNK_HEADER_BYTES > slice.len() {
            return Err("truncated GLB chunk header".into());
        }
        let len = zip::u32_at(slice, at)? as usize;
        let kind = zip::u32_at(slice, at + 4)?;
        let start = at + GLB_CHUNK_HEADER_BYTES;
        let end = start.checked_add(len).ok_or("GLB chunk length overflow")?;
        if end > slice.len() || !len.is_multiple_of(GLB_CHUNK_ALIGN) {
            return Err("invalid GLB chunk bounds".into());
        }
        if json_chunk.is_none() {
            if kind != CHUNK_JSON {
                return Err("GLB first chunk must be JSON".into());
            }
            json_chunk = Some(&slice[start..end]);
        } else if kind == CHUNK_BIN && bin_chunk.is_none() {
            bin_chunk = Some(&slice[start..end]);
        }
        at = end;
    }
    let json = json_chunk.ok_or("GLB missing JSON chunk")?;
    Ok((json, bin_chunk))
}

// Sample input: {"asset":{"version":"2.0","generator":"Blender"},"extensionsRequired":["KHR_mesh_quantization"]}.
fn validate_header(root: &Json, model: &mut Model) -> Result<()> {
    let asset = root.get("asset").ok_or("glTF missing asset header")?;
    let ver = asset
        .get("version")
        .and_then(Json::as_str)
        .ok_or("glTF missing asset.version")?;
    if ver != "2.0" && !ver.starts_with("2.") {
        return Err("only glTF 2.0 is supported".into());
    }
    model.metadata("gltf_version", ver);
    if let Some(gen_name) = asset.get("generator").and_then(Json::as_str) {
        model.metadata("generator", gen_name);
    }
    if let Some(copy) = asset.get("copyright").and_then(Json::as_str) {
        model.metadata("copyright", copy);
    }
    if let Some(reqs) = root.get("extensionsRequired").and_then(Json::as_array) {
        for ext in reqs {
            let name = ext.as_str().ok_or("invalid glTF extension name")?;
            let supported = matches!(
                name,
                "KHR_mesh_quantization"
                    | "KHR_materials_unlit"
                    | "KHR_materials_pbrSpecularGlossiness"
                    | "KHR_materials_ior"
                    | "KHR_materials_specular"
                    | "KHR_materials_emissive_strength"
                    | "KHR_materials_clearcoat"
                    | "KHR_materials_sheen"
                    | "KHR_materials_transmission"
                    | "KHR_materials_volume"
                    | "KHR_texture_transform"
                    | "KHR_lights_punctual"
            );
            if !supported {
                return Err(format!("unsupported required glTF extension: {name}"));
            }
        }
    }
    Ok(())
}

// Sample input: {"buffers":[{"byteLength":72,"uri":"scene.bin"}]} with optional GLB BIN slice or sibling Sidecar.
fn load_buffers(
    root: &Json,
    glb_bin: Option<&[u8]>,
    sidecar: Option<Sidecar<'_>>,
    max_expanded: usize,
) -> Result<Vec<Vec<u8>>> {
    let Some(arr) = root.get("buffers").and_then(Json::as_array) else {
        return Ok(Vec::new());
    };
    if arr.len() > MAX_BUFFERS {
        return Err("too many glTF buffers".into());
    }
    let mut out = Vec::with_capacity(arr.len());
    let mut total = 0usize;
    for (idx, item) in arr.iter().enumerate() {
        let declared = usize_field(item, "byteLength")?.ok_or("glTF buffer missing byteLength")?;
        if declared > max_expanded || total.saturating_add(declared) > max_expanded {
            return Err("glTF buffers exceed their bound".into());
        }
        let data = match item.get("uri").and_then(Json::as_str) {
            None => {
                if idx != 0 {
                    return Err("glTF non-zero buffer missing uri".into());
                }
                let bin = glb_bin.ok_or("glTF buffer missing uri and no GLB BIN chunk")?;
                if bin.len() < declared {
                    return Err("GLB BIN chunk shorter than declared byteLength".into());
                }
                bin[..declared].to_vec()
            }
            Some(uri) if uri.starts_with("data:") => {
                let (head, payload) = uri.split_once(',').ok_or("invalid glTF data URI")?;
                if !head.to_ascii_lowercase().ends_with(";base64") {
                    return Err("glTF data URI must be base64 encoded".into());
                }
                let mut decoded = codecs::base64_bounded(payload, max_expanded - total)?;
                if decoded.len() < declared {
                    return Err("glTF data URI shorter than declared byteLength".into());
                }
                decoded.truncate(declared);
                decoded
            }
            Some(uri) => {
                let decoded_uri = crate::paths::percent_decode_bytes(uri);
                let unsafe_uri = decoded_uri.is_empty()
                    || decoded_uri == b"."
                    || decoded_uri == b".."
                    || decoded_uri
                        .iter()
                        .any(|b| matches!(b, b'/' | b'\\' | b':' | b'?' | b'#' | 0));
                if unsafe_uri {
                    return Err("external glTF buffer URI must be a relative filename".into());
                }
                match sidecar {
                    Some(Sidecar::Refused(reason)) => return Err(reason.to_owned()),
                    None => {
                        return Err(
                            "external glTF buffer is not available; use .glb, embedded .gltf, or matching .bin"
                                .into(),
                        );
                    }
                    Some(Sidecar::Bytes { name, data: bin }) => {
                        if decoded_uri.as_slice() != name {
                            return Err(
                                "external glTF buffer name does not match sibling .bin".into()
                            );
                        }
                        if bin.len() < declared {
                            return Err("sibling .bin shorter than declared byteLength".into());
                        }
                        bin[..declared].to_vec()
                    }
                }
            }
        };
        total = total.saturating_add(data.len());
        if total > max_expanded {
            return Err("glTF buffers exceed their bound".into());
        }
        out.push(data);
    }
    Ok(out)
}

// Sample input: {"materials":[{"name":"Cobalt","pbrMetallicRoughness":{"baseColorFactor":[0.2,0.4,1.0,1.0]}}]}
fn load_materials(root: &Json, model: &mut Model) -> Result<Vec<(u32, [f32; 4])>> {
    let Some(arr) = root.get("materials").and_then(Json::as_array) else {
        return Ok(Vec::new());
    };
    if arr.len() > MAX_OBJECTS {
        return Err("too many glTF materials".into());
    }
    let mut out = Vec::with_capacity(arr.len());
    for (i, mat) in arr.iter().enumerate() {
        let name = mat
            .get("name")
            .and_then(Json::as_str)
            .filter(|s| s.len() <= MAX_NAME_BYTES)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Material {}", i + 1));
        let factor = mat
            .get("pbrMetallicRoughness")
            .and_then(|p| p.get("baseColorFactor"))
            .or_else(|| {
                mat.get("extensions")
                    .and_then(|e| e.get("KHR_materials_pbrSpecularGlossiness"))
                    .and_then(|s| s.get("diffuseFactor"))
            })
            .map(parse_linear_rgba)
            .transpose()?;
        let color = factor.map(linear_rgba_to_srgb);
        if model.materials.len() >= MAX_OBJECTS {
            return Err("too many 3D materials".into());
        }
        let id = model.materials.len() as u32;
        model.materials.push(Material { name, color });
        out.push((id, factor.unwrap_or(DEFAULT_BASE_COLOR)));
    }
    Ok(out)
}

// Sample input: JSON array [0.5, 0.25, 0.0, 1.0] in linear RGBA space.
fn parse_linear_rgba(val: &Json) -> Result<[f32; 4]> {
    let arr = val.as_array().ok_or("invalid glTF color factor")?;
    if arr.len() != 4 {
        return Err("glTF color factor must have 4 components".into());
    }
    let mut c = [0f32; 4];
    for (slot, item) in c.iter_mut().zip(arr) {
        *slot = f64_val(item)? as f32;
    }
    Ok(c)
}
