// Shared 3D data and parsers for the confined preview and thumbnail workers.
mod amf;
mod builder;
use builder::{Builder, ModelExt};
mod limits;
use limits::*;
mod bgcode;
pub(crate) mod codecs;
mod cura;
mod facts;
mod gcode;
mod gltf;
mod gltf_data;
mod gltf_scene;
mod mesh;
mod mesh_rows;
mod off;
mod ply;
mod project;
mod project_part;
mod projectmeta;
mod projectplates;
mod properties;
mod slicer;
pub use slicer::SlicerFacts;
pub mod wire;
pub(in crate::backend) mod xml;
mod xml_budget;
mod zip;

use flea::ui_logic_model_preview::wire::{Failure, Refusal};
use std::collections::BTreeMap;

pub use flea::preview_model::cache_types::*;
pub const MAX_INPUT: usize = 128 * 1024 * 1024;
pub use flea::inflate::MAX_EXPANDED;
pub(super) const THUMB_INPUT: usize = 32 * 1024 * 1024;
const THUMB_EXPANDED: usize = 64 * 1024 * 1024;
const THUMB_GEOMETRY: usize = 500_000;
pub const IDENTITY: Transform = [1., 0., 0., 0., 1., 0., 0., 0., 1., 0., 0., 0.];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    pub dimensions_mm: [f64; 3],
    pub volume_cm3: Option<f64>,
    pub surface_cm2: Option<f64>,
    pub triangles: usize,
    pub objects: usize,
    pub plates: usize,
    pub open_edges: Option<usize>,
}

pub fn supported(name: &str) -> Option<&'static str> {
    match flea::bytename::display(name)
        .rsplit_once('.')?
        .1
        .to_ascii_lowercase()
        .as_str()
    {
        "stl" => Some("stl"),
        "3mf" => Some("3mf"),
        "obj" => Some("obj"),
        "ply" => Some("ply"),
        "off" => Some("off"),
        "amf" => Some("amf"),
        "gcode" | "gco" | "g" => Some("gcode"),
        "bgcode" => Some("bgcode"),
        "glb" => Some("glb"),
        "gltf" => Some("gltf"),
        _ => None,
    }
}

#[cfg(test)]
pub(super) fn embedded_thumbnail_supported(name: &str) -> bool {
    matches!(supported(name), Some("3mf" | "gcode" | "bgcode"))
}

// Sample input: format="obj", bytes=b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n".
#[cfg(test)]
pub fn parse(format: &str, bytes: &[u8]) -> Result<Model> {
    parse_classified(format, bytes).map_err(|failure| failure.reason)
}

// Sample input: format="3mf", bytes are a ZIP containing 3D/3dmodel.model and its component parts.
#[cfg(test)]
pub fn parse_classified(format: &str, bytes: &[u8]) -> std::result::Result<Model, Failure> {
    parse_classified_with_sidecar(format, bytes, None)
}

#[derive(Clone, Copy)]
pub enum Sidecar<'a> {
    Bytes { name: &'a [u8], data: &'a [u8] },
    Refused(&'a str),
}

// Sample input: format="gltf", bytes=UTF-8 JSON, sidecar=Some(Sidecar::Bytes { name: b"a.bin", data }).
pub fn parse_classified_with_sidecar(
    format: &str,
    bytes: &[u8],
    sidecar: Option<Sidecar<'_>>,
) -> std::result::Result<Model, Failure> {
    let mut budget = xml::Budget::new();
    parse_inner(
        format,
        bytes,
        sidecar,
        &mut budget,
        Builder::preview(format),
    )
    .map_err(|reason| Failure {
        reason,
        refusal: budget.exhausted().then_some(Refusal::TooLarge),
    })
}

pub(super) fn parse_thumbnail(format: &str, bytes: &[u8], prefer_embedded: bool) -> Result<Model> {
    parse_inner(
        format,
        bytes,
        None,
        &mut xml::Budget::new(),
        Builder::thumbnail(format, prefer_embedded),
    )
}

fn parse_inner(
    format: &str,
    bytes: &[u8],
    sidecar: Option<Sidecar<'_>>,
    budget: &mut xml::Budget,
    mut model: Builder,
) -> Result<Model> {
    if bytes.is_empty() || bytes.len() > model.max_input {
        return Err("3D input exceeds its bound".into());
    }
    match format {
        "stl" => mesh::stl(bytes, &mut model)?,
        "obj" => mesh::obj(bytes, &mut model)?,
        "ply" => ply::parse(bytes, &mut model)?,
        "off" => off::parse(bytes, &mut model)?,
        "amf" => amf::parse(bytes, &mut model)?,
        "3mf" => project::parse(bytes, &mut model, budget)?,
        "gcode" => gcode::parse(bytes, &mut model)?,
        "bgcode" => bgcode::parse(bytes, &mut model)?,
        "glb" | "gltf" => gltf::parse(format, bytes, sidecar, &mut model)?,
        _ => return Err("unsupported 3D format".into()),
    }
    let prefer_embedded = model.prefer_embedded;
    let mut model = model.finish();
    if prefer_embedded && !model.thumbnails.is_empty() {
        return Ok(model);
    }
    if model.triangles.is_empty() && model.segments.is_empty() {
        return Err("3D file contains no geometry".into());
    }
    if model.plates.is_empty() {
        model.plates.push(Plate {
            name: "Plate 1".into(),
            metadata: BTreeMap::new(),
        })
    }
    if model.objects.is_empty() && !model.triangles.is_empty() {
        model.object("Object 1", 0, 0, IDENTITY)?
    }
    if model.plates.len() > MAX_PLATES
        || model
            .materials
            .iter()
            .any(|m| m.name.len() > MAX_NAME_BYTES)
        || model.plates.iter().any(|p| {
            p.name.len() > MAX_NAME_BYTES
                || p.metadata.len() > MAX_METADATA_ENTRIES
                || p.metadata.iter().any(|(k, v)| {
                    k.len() > MAX_METADATA_KEY_BYTES || v.len() > MAX_METADATA_VALUE_BYTES
                })
        })
    {
        return Err("3D names or plate metadata exceed their bound".into());
    }
    Ok(model)
}

fn number(value: &str) -> Result<f64> {
    value
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && v.abs() <= MAX_COORDINATE)
        .ok_or_else(|| "invalid 3D number".into())
}

fn text(bytes: &[u8]) -> Result<&str> {
    std::str::from_utf8(bytes)
        .ok()
        .filter(|s| !s.contains('\0'))
        .ok_or_else(|| "invalid 3D text".into())
}

fn color(value: &str) -> Result<Color> {
    let value = value.strip_prefix('#').unwrap_or(value);
    if !matches!(value.len(), 6 | 8) || !value.is_ascii() {
        return Err("invalid 3D colour".into());
    }
    let mut out = [255; 4];
    for (i, part) in value.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        out[i] = u8::from_str_radix(std::str::from_utf8(part).unwrap(), 16)
            .map_err(|_| "invalid 3D colour")?;
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) mod testdata;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod r1_tests;
#[cfg(test)]
mod review_probes;

#[cfg(test)]
mod r2_review_probes;
#[cfg(test)]
mod r2_tests;

#[cfg(test)]
mod r3_review_probes;
#[cfg(test)]
mod r3_tests;

#[cfg(test)]
mod gltf_tests;
#[cfg(test)]
mod regression_tests;

#[cfg(test)]
mod memory_tests;
#[cfg(test)]
mod mesh_rows_tests;
#[cfg(test)]
mod refusal_tests;
#[cfg(test)]
mod single_part_tests;
#[cfg(test)]
mod thumbnail_limits_tests;
