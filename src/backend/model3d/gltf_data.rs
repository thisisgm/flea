//! Bounded glTF 2.0 buffer view and accessor readers for mesh primitives.
// Sample input: accessors JSON with bufferView=0, componentType=5126 (f32), type="VEC3", count=3.
use super::{Point, Result, MAX_COORDINATE, MAX_TRIANGLES, MAX_VERTICES};
use crate::jsondoc::Json;

pub(super) const MAX_BUFFERS: usize = 64;
pub(super) const MAX_ACCESSORS: usize = 16_384;
const MIN_STRIDE: usize = 4;
const MAX_STRIDE: usize = 252;

const COMP_I8: u32 = 5120;
const COMP_U8: u32 = 5121;
const COMP_I16: u32 = 5122;
const COMP_U16: u32 = 5123;
const COMP_U32: u32 = 5125;
const COMP_F32: u32 = 5126;

pub(super) struct BufferView {
    pub(super) buffer: usize,
    pub(super) offset: usize,
    pub(super) length: usize,
    pub(super) stride: Option<usize>,
}

pub(super) struct Accessor {
    pub(super) view: Option<usize>,
    pub(super) offset: usize,
    pub(super) comp_type: u32,
    pub(super) normalized: bool,
    pub(super) count: usize,
    pub(super) lanes: usize,
    pub(super) sparse: Option<Sparse>,
}

pub(super) struct Sparse {
    count: usize,
    idx_view: usize,
    idx_offset: usize,
    idx_type: u32,
    val_view: usize,
    val_offset: usize,
}

pub(super) fn usize_field(obj: &Json, key: &str) -> Result<Option<usize>> {
    let Some(val) = obj.get(key) else {
        return Ok(None);
    };
    let n = val.as_f64().ok_or("invalid glTF integer")?;
    if !n.is_finite() || n < 0. || n.fract() != 0. || n > usize::MAX as f64 {
        return Err("invalid glTF integer".into());
    }
    Ok(Some(n as usize))
}

pub(super) fn f64_val(val: &Json) -> Result<f64> {
    val.as_f64()
        .filter(|v| v.is_finite() && v.abs() <= MAX_COORDINATE)
        .ok_or_else(|| "invalid glTF number".into())
}

// Sample input: {"bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":48,"byteStride":12}]}
pub(super) fn parse_views(root: &Json, buf_lens: &[usize]) -> Result<Vec<BufferView>> {
    let Some(arr) = root.get("bufferViews").and_then(Json::as_array) else {
        return Ok(Vec::new());
    };
    if arr.len() > MAX_ACCESSORS {
        return Err("too many glTF buffer views".into());
    }
    let mut views = Vec::with_capacity(arr.len());
    for item in arr {
        let buffer = usize_field(item, "buffer")?.ok_or("glTF bufferView missing buffer")?;
        let offset = usize_field(item, "byteOffset")?.unwrap_or(0);
        let length =
            usize_field(item, "byteLength")?.ok_or("glTF bufferView missing byteLength")?;
        let stride = usize_field(item, "byteStride")?;
        let end = offset
            .checked_add(length)
            .ok_or("glTF bufferView offset overflow")?;
        let buf_len = *buf_lens
            .get(buffer)
            .ok_or("glTF bufferView buffer out of range")?;
        if end > buf_len {
            return Err("glTF bufferView exceeds buffer".into());
        }
        if let Some(s) = stride {
            if !(MIN_STRIDE..=MAX_STRIDE).contains(&s) || !s.is_multiple_of(MIN_STRIDE) {
                return Err("invalid glTF byteStride".into());
            }
        }
        views.push(BufferView {
            buffer,
            offset,
            length,
            stride,
        });
    }
    Ok(views)
}

// Sample input: {"accessors":[{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3"}]}
pub(super) fn parse_accessors(root: &Json, views: &[BufferView]) -> Result<Vec<Accessor>> {
    let Some(arr) = root.get("accessors").and_then(Json::as_array) else {
        return Ok(Vec::new());
    };
    if arr.len() > MAX_ACCESSORS {
        return Err("too many glTF accessors".into());
    }
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let view = usize_field(item, "bufferView")?;
        let offset = usize_field(item, "byteOffset")?.unwrap_or(0);
        let comp_type = usize_field(item, "componentType")?
            .and_then(|v| u32::try_from(v).ok())
            .ok_or("glTF accessor missing componentType")?;
        let normalized = item
            .get("normalized")
            .and_then(Json::as_bool)
            .unwrap_or(false);
        let count = usize_field(item, "count")?.ok_or("glTF accessor missing count")?;
        let lanes = match item.get("type").and_then(Json::as_str) {
            Some("SCALAR") => 1,
            Some("VEC2") => 2,
            Some("VEC3") => 3,
            Some("VEC4") => 4,
            Some("MAT2") => 4,
            Some("MAT3") => 9,
            Some("MAT4") => 16,
            _ => return Err("invalid glTF accessor type".into()),
        };
        let comp_size = component_bytes(comp_type)?;
        let elem_size = comp_size
            .checked_mul(lanes)
            .ok_or("glTF element size overflow")?;
        if let Some(vi) = view {
            let bv = views
                .get(vi)
                .ok_or("glTF accessor bufferView out of range")?;
            check_span(bv, offset, elem_size, count, true)?;
        } else if offset != 0 {
            return Err("glTF zero-initialized accessor has non-zero byteOffset".into());
        }
        let sparse = parse_sparse(item.get("sparse"), views, count, elem_size)?;
        out.push(Accessor {
            view,
            offset,
            comp_type,
            normalized,
            count,
            lanes,
            sparse,
        });
    }
    Ok(out)
}

// Sample input: {"count":1,"indices":{"bufferView":2,"componentType":5121},"values":{"bufferView":3}}
fn parse_sparse(
    val: Option<&Json>,
    views: &[BufferView],
    total: usize,
    elem_size: usize,
) -> Result<Option<Sparse>> {
    let Some(sp) = val else { return Ok(None) };
    let count = usize_field(sp, "count")?.ok_or("glTF sparse missing count")?;
    if count > total {
        return Err("glTF sparse count exceeds accessor count".into());
    }
    let idx = sp.get("indices").ok_or("glTF sparse missing indices")?;
    let val_obj = sp.get("values").ok_or("glTF sparse missing values")?;
    let idx_view =
        usize_field(idx, "bufferView")?.ok_or("glTF sparse indices missing bufferView")?;
    let idx_offset = usize_field(idx, "byteOffset")?.unwrap_or(0);
    let idx_type = usize_field(idx, "componentType")?
        .and_then(|v| u32::try_from(v).ok())
        .ok_or("glTF sparse indices missing componentType")?;
    if !matches!(idx_type, COMP_U8 | COMP_U16 | COMP_U32) {
        return Err("invalid glTF sparse index componentType".into());
    }
    let val_view =
        usize_field(val_obj, "bufferView")?.ok_or("glTF sparse values missing bufferView")?;
    let val_offset = usize_field(val_obj, "byteOffset")?.unwrap_or(0);
    let ibv = views
        .get(idx_view)
        .ok_or("glTF sparse index view out of range")?;
    let vbv = views
        .get(val_view)
        .ok_or("glTF sparse value view out of range")?;
    if ibv.stride.is_some() || vbv.stride.is_some() {
        return Err("glTF sparse bufferView cannot specify byteStride".into());
    }
    check_span(ibv, idx_offset, component_bytes(idx_type)?, count, false)?;
    check_span(vbv, val_offset, elem_size, count, false)?;
    Ok(Some(Sparse {
        count,
        idx_view,
        idx_offset,
        idx_type,
        val_view,
        val_offset,
    }))
}

fn check_span(
    bv: &BufferView,
    offset: usize,
    elem_size: usize,
    count: usize,
    allow_stride: bool,
) -> Result<()> {
    let stride = if allow_stride {
        bv.stride.unwrap_or(elem_size)
    } else {
        elem_size
    };
    if stride < elem_size {
        return Err("glTF byteStride smaller than element".into());
    }
    let needed = if count == 0 {
        0
    } else {
        (count - 1)
            .checked_mul(stride)
            .and_then(|n| n.checked_add(elem_size))
            .ok_or("glTF accessor span overflow")?
    };
    let end = offset
        .checked_add(needed)
        .ok_or("glTF accessor offset overflow")?;
    if end > bv.length {
        return Err("glTF accessor exceeds bufferView".into());
    }
    Ok(())
}

fn component_bytes(comp_type: u32) -> Result<usize> {
    match comp_type {
        COMP_I8 | COMP_U8 => Ok(1),
        COMP_I16 | COMP_U16 => Ok(2),
        COMP_U32 | COMP_F32 => Ok(4),
        _ => Err("invalid glTF componentType".into()),
    }
}

fn view_slice<'a>(bv: &BufferView, buffers: &'a [Vec<u8>]) -> &'a [u8] {
    &buffers[bv.buffer][bv.offset..bv.offset + bv.length]
}

fn read_scalar(bytes: &[u8], comp_type: u32, normalized: bool) -> Result<f32> {
    let v = match (comp_type, normalized) {
        (COMP_I8, true) => (f32::from(bytes[0] as i8) / i8::MAX as f32).max(-1.),
        (COMP_I8, false) => f32::from(bytes[0] as i8),
        (COMP_U8, true) => f32::from(bytes[0]) / f32::from(u8::MAX),
        (COMP_U8, false) => f32::from(bytes[0]),
        (COMP_I16, true) => {
            (f32::from(i16::from_le_bytes([bytes[0], bytes[1]])) / f32::from(i16::MAX)).max(-1.)
        }
        (COMP_I16, false) => f32::from(i16::from_le_bytes([bytes[0], bytes[1]])),
        (COMP_U16, true) => {
            f32::from(u16::from_le_bytes([bytes[0], bytes[1]])) / f32::from(u16::MAX)
        }
        (COMP_U16, false) => f32::from(u16::from_le_bytes([bytes[0], bytes[1]])),
        (COMP_F32, _) => f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
        _ => return Err("unsupported glTF attribute componentType".into()),
    };
    if !v.is_finite() {
        return Err("non-finite glTF attribute value".into());
    }
    Ok(v)
}

fn read_index(bytes: &[u8], comp_type: u32) -> Result<u32> {
    match comp_type {
        COMP_U8 => Ok(u32::from(bytes[0])),
        COMP_U16 => Ok(u32::from(u16::from_le_bytes([bytes[0], bytes[1]]))),
        COMP_U32 => Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])),
        _ => Err("unsupported glTF index componentType".into()),
    }
}

fn read_vec_f32<const N: usize>(
    acc: &Accessor,
    views: &[BufferView],
    buffers: &[Vec<u8>],
) -> Result<Vec<[f32; N]>> {
    if acc.count > MAX_VERTICES {
        return Err("glTF vertex count exceeds its bound".into());
    }
    let cs = component_bytes(acc.comp_type)?;
    let elem_size = cs * acc.lanes;
    let mut out = vec![[0f32; N]; acc.count];
    if let Some(vi) = acc.view {
        let bv = &views[vi];
        let base = view_slice(bv, buffers);
        let stride = bv.stride.unwrap_or(elem_size);
        for (i, slot) in out.iter_mut().enumerate() {
            let at = acc.offset + i * stride;
            for (k, cell) in slot.iter_mut().enumerate().take(acc.lanes.min(N)) {
                *cell = read_scalar(&base[at + k * cs..], acc.comp_type, acc.normalized)?;
            }
        }
    }
    if let Some(sp) = &acc.sparse {
        let (ibase, vbase) = (
            view_slice(&views[sp.idx_view], buffers),
            view_slice(&views[sp.val_view], buffers),
        );
        let ics = component_bytes(sp.idx_type)?;
        for i in 0..sp.count {
            let target = read_index(&ibase[sp.idx_offset + i * ics..], sp.idx_type)? as usize;
            let slot = out
                .get_mut(target)
                .ok_or("glTF sparse index out of range")?;
            let at = sp.val_offset + i * elem_size;
            for (k, cell) in slot.iter_mut().enumerate().take(acc.lanes.min(N)) {
                *cell = read_scalar(&vbase[at + k * cs..], acc.comp_type, acc.normalized)?;
            }
        }
    }
    Ok(out)
}

pub(super) fn read_positions(
    acc: &Accessor,
    views: &[BufferView],
    buffers: &[Vec<u8>],
) -> Result<Vec<Point>> {
    let valid_comp = matches!(
        acc.comp_type,
        COMP_I8 | COMP_U8 | COMP_I16 | COMP_U16 | COMP_F32
    );
    if acc.lanes != 3 || !valid_comp {
        return Err("glTF POSITION accessor must be VEC3".into());
    }
    read_vec_f32::<3>(acc, views, buffers)
}

pub(super) fn read_colors(
    acc: &Accessor,
    views: &[BufferView],
    buffers: &[Vec<u8>],
) -> Result<Vec<[f32; 4]>> {
    if !matches!(acc.lanes, 3 | 4) || !matches!(acc.comp_type, COMP_U8 | COMP_U16 | COMP_F32) {
        return Err("glTF COLOR_0 accessor must be VEC3 or VEC4".into());
    }
    if matches!(acc.comp_type, COMP_U8 | COMP_U16) && !acc.normalized {
        return Err("integer glTF COLOR_0 must be normalized".into());
    }
    let mut raw = read_vec_f32::<4>(acc, views, buffers)?;
    if acc.lanes == 3 {
        for v in &mut raw {
            v[3] = 1.;
        }
    }
    Ok(raw)
}

pub(super) fn read_indices(
    acc: &Accessor,
    views: &[BufferView],
    buffers: &[Vec<u8>],
) -> Result<Vec<u32>> {
    if acc.lanes != 1 || !matches!(acc.comp_type, COMP_U8 | COMP_U16 | COMP_U32) || acc.normalized {
        return Err("glTF indices accessor must be unsigned integer SCALAR".into());
    }
    if acc.count > MAX_TRIANGLES * 3 {
        return Err("glTF index count exceeds its bound".into());
    }
    let mut out = vec![0u32; acc.count];
    let cs = component_bytes(acc.comp_type)?;
    if let Some(vi) = acc.view {
        let bv = &views[vi];
        let base = view_slice(bv, buffers);
        let stride = bv.stride.unwrap_or(cs);
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = read_index(&base[acc.offset + i * stride..], acc.comp_type)?;
        }
    }
    if let Some(sp) = &acc.sparse {
        let (ibase, vbase) = (
            view_slice(&views[sp.idx_view], buffers),
            view_slice(&views[sp.val_view], buffers),
        );
        let ics = component_bytes(sp.idx_type)?;
        for i in 0..sp.count {
            let target = read_index(&ibase[sp.idx_offset + i * ics..], sp.idx_type)? as usize;
            let slot = out
                .get_mut(target)
                .ok_or("glTF sparse index out of range")?;
            *slot = read_index(&vbase[sp.val_offset + i * cs..], acc.comp_type)?;
        }
    }
    Ok(out)
}
