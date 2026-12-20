use super::color::CadColor;
use super::entities::{Common, Entity, Vertex};
use super::entities_spline::parse_spline;
use super::stream::{collect_props, Cursor, Pair};
use super::{DxfError, MAX_SEGMENTS};

pub(super) fn prop_f64(props: &[Pair<'_>], code: i32) -> Option<f64> {
    props
        .iter()
        .rev()
        .find(|p| p.code == code)
        .and_then(|p| p.val.as_f64())
}

pub(super) fn prop_i64(props: &[Pair<'_>], code: i32) -> Option<i64> {
    props
        .iter()
        .rev()
        .find(|p| p.code == code)
        .and_then(|p| p.val.as_i64())
}

pub(super) fn point2(props: &[Pair<'_>], cx: i32, cy: i32) -> [f64; 2] {
    [
        prop_f64(props, cx).unwrap_or(0.0),
        prop_f64(props, cy).unwrap_or(0.0),
    ]
}

pub(super) fn finite_z(z: Option<f64>) -> f64 {
    z.filter(|z| z.is_finite()).unwrap_or(0.0)
}

fn elevation(props: &[Pair<'_>], code: i32) -> f64 {
    finite_z(prop_f64(props, code))
}

pub(super) fn point3(props: &[Pair<'_>], x_code: i32) -> [f64; 3] {
    let [x, y] = point2(props, x_code, x_code + 10);
    [x, y, elevation(props, x_code + 20)]
}

fn extrusion(props: &[Pair<'_>]) -> [f64; 3] {
    [
        prop_f64(props, 210).unwrap_or(0.0),
        prop_f64(props, 220).unwrap_or(0.0),
        prop_f64(props, 230).unwrap_or(1.0),
    ]
}

pub(super) fn common(props: &[Pair<'_>]) -> Common {
    let mut c = Common::default();
    let mut aci = None;
    let mut true_color = None;
    for p in props {
        match p.code {
            8 => {
                if let Some(s) = p.as_str() {
                    c.layer = s.to_ascii_uppercase();
                }
            }
            60 => c.invisible = p.val.as_i64() == Some(1),
            62 => aci = p.val.as_i64(),
            420 => {
                true_color = p
                    .val
                    .as_i64()
                    .map(|v| (v as u32) & 0x00FF_FFFF);
            }
            67 => c.paper = p.val.as_i64() == Some(1),
            _ => {}
        }
    }
    c.color = if let Some(v) = true_color {
        CadColor::TrueColor(v)
    } else {
        match aci {
            Some(0) => CadColor::ByBlock,
            Some(n) if (1..=255).contains(&n) => CadColor::Aci(n as u8),
            _ => CadColor::ByLayer,
        }
    };
    c
}

pub(super) fn prop_str<'a>(props: &[Pair<'a>], code: i32) -> Option<&'a str> {
    props
        .iter()
        .rev()
        .find(|p| p.code == code)
        .and_then(Pair::as_str)
}

fn parse_polyline(
    cur: &mut Cursor<'_>,
    props: &[Pair<'_>],
) -> Result<Option<Entity>, DxfError> {
    let c = common(props);
    let flags = prop_i64(props, 70).unwrap_or(0);
    let closed = (flags & 1) != 0;
    let skip = (flags & (16 | 64)) != 0;
    let is_3d = (flags & 8) != 0;
    let (extrusion, header_z) = if is_3d {
        ([0.0, 0.0, 1.0], 0.0)
    } else {
        (extrusion(props), elevation(props, 30))
    };
    let mut verts = Vec::new();
    loop {
        let Some(vp) = cur.next()? else {
            return Err(DxfError::Malformed);
        };
        if vp.code != 0 {
            continue;
        }
        let Some(vn) = vp.as_str() else {
            continue;
        };
        if vn.eq_ignore_ascii_case("SEQEND") {
            let _ = collect_props(cur)?;
            break;
        }
        if !vn.eq_ignore_ascii_case("VERTEX") {
            return Err(DxfError::Malformed);
        }
        let vprops = collect_props(cur)?;
        if !skip {
            if verts.len() >= MAX_SEGMENTS {
                return Err(DxfError::LimitExceeded);
            }
            let [x, y] = point2(&vprops, 10, 20);
            let z = if header_z != 0.0 {
                header_z
            } else {
                elevation(&vprops, 30)
            };
            let bulge = if is_3d { 0.0 } else { prop_f64(&vprops, 42).unwrap_or(0.0) };
            verts.push(Vertex { x, y, z, bulge });
        }
    }
    if skip || verts.is_empty() {
        return Ok(None);
    }
    Ok(Some(Entity::Polyline { c, verts, closed, extrusion }))
}

fn parse_face(props: &[Pair<'_>], uses_ocs: bool) -> Entity {
    let mut pts = [10, 11, 12, 13].map(|code| point3(props, code));
    let extrusion = if uses_ocs {
        pts = [pts[0], pts[1], pts[3], pts[2]];
        Some(extrusion(props))
    } else {
        None
    };
    Entity::Face { c: common(props), pts, extrusion }
}

fn parse_insert(props: &[Pair<'_>]) -> Entity {
    let scale = [
        prop_f64(props, 41).unwrap_or(1.0),
        prop_f64(props, 42).unwrap_or(1.0),
        prop_f64(props, 43).unwrap_or(1.0),
    ];
    let count = |v: i64| v.clamp(1, 1024) as u32;
    Entity::Insert {
        c: common(props),
        name: prop_str(props, 2).unwrap_or_default().to_ascii_uppercase(),
        pos: point3(props, 10),
        scale,
        rot: prop_f64(props, 50).unwrap_or(0.0).to_radians(),
        cols: count(prop_i64(props, 70).unwrap_or(1)),
        rows: count(prop_i64(props, 71).unwrap_or(1)),
        col_space: prop_f64(props, 44).unwrap_or(0.0),
        row_space: prop_f64(props, 45).unwrap_or(0.0),
        extrusion: extrusion(props),
    }
}

pub(super) fn parse_entity(
    cur: &mut Cursor<'_>,
    name: &str,
) -> Result<Option<Entity>, DxfError> {
    let props = collect_props(cur)?;
    if name.eq_ignore_ascii_case("LINE") {
        let c = common(&props);
        return Ok(Some(Entity::Line {
            c,
            a: point3(&props, 10),
            b: point3(&props, 11),
        }));
    }
    if name.eq_ignore_ascii_case("LWPOLYLINE") {
        let c = common(&props);
        let closed = (prop_i64(&props, 70).unwrap_or(0) & 1) != 0;
        let mut verts: Vec<Vertex> = Vec::new();
        for p in &props {
            match p.code {
                10 => {
                    if verts.len() >= MAX_SEGMENTS {
                        return Err(DxfError::LimitExceeded);
                    }
                    verts.push(Vertex {
                        x: p.val.as_f64().unwrap_or(0.0),
                        y: 0.0,
                        z: 0.0,
                        bulge: 0.0,
                    });
                }
                20 => {
                    if let Some(v) = verts.last_mut() {
                        v.y = p.val.as_f64().unwrap_or(0.0);
                    }
                }
                42 => {
                    if let Some(v) = verts.last_mut() {
                        v.bulge = p.val.as_f64().unwrap_or(0.0);
                    }
                }
                _ => {}
            }
        }
        return Ok(Some(Entity::LwPolyline {
            c,
            verts,
            closed,
            elevation: elevation(&props, 38),
            extrusion: extrusion(&props),
        }));
    }
    if name.eq_ignore_ascii_case("POLYLINE") {
        return parse_polyline(cur, &props);
    }
    let make = if name.eq_ignore_ascii_case("CIRCLE") {
        Some(Entity::Circle {
            c: common(&props),
            center: point2(&props, 10, 20),
            z: elevation(&props, 30),
            r: prop_f64(&props, 40).unwrap_or(0.0).abs(),
            extrusion: extrusion(&props),
        })
    } else if name.eq_ignore_ascii_case("ARC") {
        Some(Entity::Arc {
            c: common(&props),
            center: point2(&props, 10, 20),
            z: elevation(&props, 30),
            r: prop_f64(&props, 40).unwrap_or(0.0).abs(),
            a0: prop_f64(&props, 50).unwrap_or(0.0).to_radians(),
            a1: prop_f64(&props, 51).unwrap_or(360.0).to_radians(),
            extrusion: extrusion(&props),
        })
    } else if name.eq_ignore_ascii_case("ELLIPSE") {
        Some(Entity::Ellipse {
            c: common(&props),
            center: point3(&props, 10),
            major: point3(&props, 11),
            extrusion: extrusion(&props),
            ratio: prop_f64(&props, 40).unwrap_or(1.0).abs(),
            t0: prop_f64(&props, 41).unwrap_or(0.0),
            t1: prop_f64(&props, 42).unwrap_or(std::f64::consts::TAU),
        })
    } else if name.eq_ignore_ascii_case("SPLINE") {
        return parse_spline(&props);
    } else if name.eq_ignore_ascii_case("SOLID") || name.eq_ignore_ascii_case("TRACE") {
        Some(parse_face(&props, true))
    } else if name.eq_ignore_ascii_case("3DFACE") {
        Some(parse_face(&props, false))
    } else if name.eq_ignore_ascii_case("POINT") {
        Some(Entity::Point { c: common(&props), p: point3(&props, 10) })
    } else if name.eq_ignore_ascii_case("INSERT") {
        Some(parse_insert(&props))
    } else {
        None
    };
    Ok(make)
}
