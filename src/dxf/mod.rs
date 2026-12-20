mod bounds;
mod color;
mod entities;
mod entities_parse;
mod entities_spline;
mod curves;
mod geometry;
mod shapes;
mod raster;
mod stream;
mod tables;
#[cfg(test)]
mod tests;

pub const MAX_INPUT_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_RASTER_EDGE: u32 = 8192;
pub const MAX_GROUPS: usize = 2_000_000;
pub const MAX_ENTITIES: usize = 200_000;
pub const MAX_SEGMENTS: usize = 500_000;
pub const MAX_BLOCKS: usize = 4_096;
pub const MAX_BLOCK_ENTITIES: usize = 65_536;
pub const MAX_INSERT_DEPTH: usize = 8;
pub const MAX_SPLINE_KNOTS: usize = 4_096;
pub const MAX_SPLINE_CTRL: usize = 4_096;
pub const MAX_CURVE_STEPS: usize = 256;

const MAX_PIXELS: u64 = 16_777_216;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DxfError {
    TooLarge,
    NotDxf,
    Malformed,
    Empty,
    LimitExceeded,
}

impl std::fmt::Display for DxfError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match self {
            DxfError::TooLarge => "DXF input exceeds size limit",
            DxfError::NotDxf => "input is not DXF",
            DxfError::Malformed => "malformed DXF",
            DxfError::Empty => "DXF drawing is empty",
            DxfError::LimitExceeded => "DXF limit exceeded",
        };
        f.write_str(text)
    }
}

impl std::error::Error for DxfError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CanvasStyle {
    DarkCad,
    LightPaper,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelOrder {
    Rgba,
    Bgra,
}

#[derive(Debug)]
pub struct Rendered {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

fn normalize_aspect(w: f64, h: f64) -> (u32, u32) {
    let long = w.max(h);
    let rw = (w / long * 1000.0).round().clamp(1.0, 1000.0) as u32;
    let rh = (h / long * 1000.0).round().clamp(1.0, 1000.0) as u32;
    if f64::from(rw) > f64::from(rh) * 6.0 {
        (1000, 167)
    } else if f64::from(rh) > f64::from(rw) * 6.0 {
        (167, 1000)
    } else {
        (rw, rh)
    }
}

pub fn header_aspect(head: &[u8]) -> Option<(u32, u32)> {
    let slice = &head[..head.len().min(64 * 1024)];
    if !stream::is_dxf_magic(slice) {
        return None;
    }
    let mut extents = tables::HeaderExtents::default();
    if let Ok(mut pairs) = stream::PairStream::new(slice) {
        while let Ok(Some(p)) = pairs.next_pair() {
            if p.code == 0
                && p.as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case("ENDSEC"))
            {
                break;
            }
            extents.feed(&p);
        }
    }
    match extents.extent() {
        Some((w, h)) if w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0 => {
            Some(normalize_aspect(w, h))
        }
        _ => Some((1000, 750)),
    }
}

fn load(bytes: &[u8], max_edge: u32) -> Result<(Vec<geometry::Primitive>, bounds::Bounds), DxfError> {
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(DxfError::TooLarge);
    }
    let doc = entities::parse_document(bytes)?;
    let prims = geometry::flatten(&doc, max_edge)?;
    if prims.is_empty() {
        return Err(DxfError::Empty);
    }
    let bounds = bounds::Bounds::compute(&prims).ok_or(DxfError::Empty)?;
    Ok((prims, bounds))
}

pub fn render_thumbnail(bytes: &[u8], max_edge: u32) -> Result<Rendered, DxfError> {
    let edge = max_edge.clamp(1, MAX_RASTER_EDGE);
    let (prims, bounds) = load(bytes, edge)?;
    let (width, height) = bounds::fit_box(&bounds, edge);
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(DxfError::LimitExceeded);
    }
    let view = bounds::View::fit(&bounds, width, height);
    let pixels = raster::render(
        &prims,
        &view,
        width,
        height,
        CanvasStyle::DarkCad,
        ChannelOrder::Rgba,
    )?;
    Ok(Rendered { width, height, pixels })
}

pub fn render_canvas(
    bytes: &[u8],
    width: u32,
    height: u32,
    style: CanvasStyle,
    order: ChannelOrder,
) -> Result<Rendered, DxfError> {
    let width = width.clamp(1, MAX_RASTER_EDGE);
    let height = height.clamp(1, MAX_RASTER_EDGE);
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(DxfError::LimitExceeded);
    }
    let (prims, bounds) = load(bytes, width.max(height))?;
    let view = bounds::View::fit(&bounds, width, height);
    let pixels = raster::render(&prims, &view, width, height, style, order)?;
    Ok(Rendered { width, height, pixels })
}
