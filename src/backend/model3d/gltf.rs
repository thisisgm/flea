//! Bounded glTF 2.0 and GLB container, buffer, and material loader.
use super::gltf_data::{
    f64_val, linear_to_srgb, parse_accessors, parse_views, usize_field, MAX_BUFFERS,
};
use super::gltf_scene::{walk_scene, SceneCtx};
use super::limits::MAX_NAME_BYTES;
use super::{codecs, zip, Color, Material, Model, Result, MAX_EXPANDED, MAX_OBJECTS};
use crate::jsondoc::{self, Json};

const GLB_MAGIC: u32 = 0x4654_6C67; // "glTF"
const CHUNK_JSON: u32 = 0x4E4F_534A; // "JSON"
const CHUNK_BIN: u32 = 0x004E_4942; // "BIN\0"

pub(super) fn parse(
    format: &str,
    bytes: &[u8],
    sidecar: Option<(&str, &[u8])>,
    model: &mut Model,
) -> Result<()> {
    let (json_bytes, glb_bin) = if format == "glb" {
        unpack_glb(bytes)?
    } else {
        (bytes, None)
    };
    let root = jsondoc::parse(super::text(json_bytes)?)?;
    validate_header(&root, model)?;
    let buffers = load_buffers(&root, glb_bin, sidecar)?;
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

fn unpack_glb(bytes: &[u8]) -> Result<(&[u8], Option<&[u8]>)> {
    if bytes.len() < 20 {
        return Err("truncated GLB header".into());
    }
    if zip::u32_at(bytes, 0)? != GLB_MAGIC {
        return Err("invalid GLB magic".into());
    }
    if zip::u32_at(bytes, 4)? != 2 {
        return Err("unsupported GLB version".into());
    }
    let total = zip::u32_at(bytes, 8)? as usize;
    if total < 20 || total > bytes.len() {
        return Err("invalid GLB length".into());
    }
    let slice = &bytes[..total];
    let mut at = 12usize;
    let mut json_chunk = None;
    let mut bin_chunk = None;
    while at < slice.len() {
        if at + 8 > slice.len() {
            return Err("truncated GLB chunk header".into());
        }
        let len = zip::u32_at(slice, at)? as usize;
        let kind = zip::u32_at(slice, at + 4)?;
        let start = at + 8;
        let end = start.checked_add(len).ok_or("GLB chunk length overflow")?;
        if end > slice.len() || !len.is_multiple_of(4) {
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

fn load_buffers(
    root: &Json,
    glb_bin: Option<&[u8]>,
    sidecar: Option<(&str, &[u8])>,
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
        if declared > MAX_EXPANDED || total.saturating_add(declared) > MAX_EXPANDED {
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
                let decoded = codecs::base64_bounded(payload, MAX_EXPANDED - total)?;
                if decoded.len() < declared {
                    return Err("glTF data URI shorter than declared byteLength".into());
                }
                decoded
            }
            Some(uri) => {
                let decoded_uri = crate::paths::percent_decode(uri);
                if decoded_uri.is_empty()
                    || decoded_uri.contains(['/', '\\', ':', '?', '#', '\0'])
                    || decoded_uri == "."
                    || decoded_uri == ".."
                {
                    return Err("external glTF buffer URI is refused".into());
                }
                let Some((expected, bin)) = sidecar else {
                    return Err(
                        "external glTF buffer is not available; use .glb, embedded .gltf, or matching .bin"
                            .into(),
                    );
                };
                if decoded_uri != expected {
                    return Err("external glTF buffer name does not match sibling .bin".into());
                }
                if bin.len() < declared {
                    return Err("sibling .bin shorter than declared byteLength".into());
                }
                bin[..declared].to_vec()
            }
        };
        total = total.saturating_add(data.len());
        if total > MAX_EXPANDED {
            return Err("glTF buffers exceed their bound".into());
        }
        out.push(data);
    }
    Ok(out)
}

fn load_materials(root: &Json, model: &mut Model) -> Result<Vec<u32>> {
    let Some(arr) = root.get("materials").and_then(Json::as_array) else {
        return Ok(Vec::new());
    };
    if arr.len() > MAX_OBJECTS {
        return Err("too many glTF materials".into());
    }
    let mut ids = Vec::with_capacity(arr.len());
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
            });
        let color = factor.map(parse_rgba).transpose()?;
        if model.materials.len() >= MAX_OBJECTS {
            return Err("too many 3D materials".into());
        }
        let id = model.materials.len() as u32;
        model.materials.push(Material { name, color });
        ids.push(id);
    }
    Ok(ids)
}

fn parse_rgba(val: &Json) -> Result<Color> {
    let arr = val.as_array().ok_or("invalid glTF color factor")?;
    if arr.len() != 4 {
        return Err("glTF color factor must have 4 components".into());
    }
    let mut c = [0f32; 4];
    for (slot, item) in c.iter_mut().zip(arr) {
        *slot = f64_val(item)? as f32;
    }
    Ok([
        linear_to_srgb(c[0]),
        linear_to_srgb(c[1]),
        linear_to_srgb(c[2]),
        (c[3].clamp(0., 1.) * 255.).round() as u8,
    ])
}
