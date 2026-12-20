use super::color::{resolve_entity, Ink};
use super::entities::{Block, Document, Entity};
use super::tables::Tables;
use super::{DxfError, MAX_CURVE_STEPS, MAX_INSERT_DEPTH, MAX_SEGMENTS};
use std::collections::HashMap;

const COARSE_CURVE_EDGE: u32 = 768;
const MAX_SPLINE_WORK: u64 = 16_000_000;
const MAX_INSERT_INSTANCES: u32 = 50_000;
const MAX_INSERT_GRID: u32 = 1024;
const MAX_EXPANDED_ENTITIES: usize = 2_000_000;

pub(super) enum Primitive {
    Segment { a: [f64; 2], b: [f64; 2], ink: Ink },
    Tri { p: [[f64; 2]; 3], ink: Ink },
    Dot { p: [f64; 2], ink: Ink },
}

#[derive(Clone, Copy)]
pub(super) struct Mat {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    e: f64,
    f: f64,
}

impl Mat {
    const IDENTITY: Self = Self { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };

    pub(super) fn translate(x: f64, y: f64) -> Self {
        Self { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: x, f: y }
    }

    pub(super) fn rotate(angle: f64) -> Self {
        let (sin, cos) = angle.sin_cos();
        Self { a: cos, b: sin, c: -sin, d: cos, e: 0.0, f: 0.0 }
    }

    pub(super) fn scale(x: f64, y: f64) -> Self {
        Self { a: x, b: 0.0, c: 0.0, d: y, e: 0.0, f: 0.0 }
    }

    pub(super) fn compose(self, o: Self) -> Self {
        Self {
            a: self.a * o.a + self.c * o.b,
            b: self.b * o.a + self.d * o.b,
            c: self.a * o.c + self.c * o.d,
            d: self.b * o.c + self.d * o.d,
            e: self.a * o.e + self.c * o.f + self.e,
            f: self.b * o.e + self.d * o.f + self.f,
        }
    }

    fn is_finite(self) -> bool {
        [self.a, self.b, self.c, self.d, self.e, self.f]
            .iter()
            .all(|v| v.is_finite())
    }

    pub(super) fn apply(self, p: [f64; 2]) -> [f64; 2] {
        [
            self.a * p[0] + self.c * p[1] + self.e,
            self.b * p[0] + self.d * p[1] + self.f,
        ]
    }
}

fn ocs_to_wcs_2d(extrusion: [f64; 3]) -> Mat {
    let [ex, ey, ez] = extrusion;
    if extrusion == [0.0, 0.0, 1.0] || !extrusion.iter().all(|v| v.is_finite()) {
        return Mat::IDENTITY;
    }
    let scale = ex.abs().max(ey.abs()).max(ez.abs());
    if scale == 0.0 {
        return Mat::IDENTITY;
    }
    let [x, y, z] = extrusion.map(|v| v / scale);
    let length = x.hypot(y).hypot(z);
    if scale * length < 1e-12 {
        return Mat::IDENTITY;
    }
    let [nx, ny, nz] = [x / length, y / length, z / length];
    // The arbitrary axis uses Y cross N near the poles and Z cross N elsewhere.
    let axis = if nx.abs() < 1.0 / 64.0 && ny.abs() < 1.0 / 64.0 {
        [nz, 0.0, -nx]
    } else {
        [-ny, nx, 0.0]
    };
    let length = axis[0].hypot(axis[1]).hypot(axis[2]);
    let [ax, ay, az] = axis.map(|v| v / length);
    // The other column is the XY projection of N cross Ax; both axes are unit length.
    Mat { a: ax, b: ay, c: ny * az - nz * ay, d: nz * ax - nx * az, e: 0.0, f: 0.0 }
}

fn finite(p: [f64; 2]) -> bool {
    p[0].is_finite() && p[1].is_finite()
}

pub(super) fn flatten(doc: &Document, max_edge: u32) -> Result<Vec<Primitive>, DxfError> {
    let blocks: HashMap<&str, &Block> = doc
        .blocks
        .iter()
        .map(|b| (b.name.as_str(), b))
        .collect();
    let mut f = Flattener {
        tables: &doc.tables,
        blocks,
        prims: Vec::new(),
        inserts: 0,
        expanded: 0,
        spline_work: 0,
        max_edge,
        stack: Vec::new(),
    };
    match f.flatten_entities(doc) {
        Err(DxfError::LimitExceeded)
            if max_edge > COARSE_CURVE_EDGE && f.spline_work <= MAX_SPLINE_WORK =>
        {
            f.prims.clear();
            f.inserts = 0;
            f.expanded = 0;
            f.stack.clear();
            f.max_edge = COARSE_CURVE_EDGE;
            // Both attempts draw from the same spline work budget.
            f.flatten_entities(doc)?;
        }
        result => result?,
    }
    Ok(f.prims)
}

pub(super) struct Flattener<'a> {
    tables: &'a Tables,
    blocks: HashMap<&'a str, &'a Block>,
    prims: Vec<Primitive>,
    inserts: u32,
    expanded: usize,
    spline_work: u64,
    max_edge: u32,
    stack: Vec<&'a str>,
}

impl<'a> Flattener<'a> {
    fn flatten_entities(&mut self, doc: &Document) -> Result<(), DxfError> {
        for entity in &doc.model {
            self.entity(entity, Mat::IDENTITY, None, None, 0)?;
        }
        if self.prims.is_empty() {
            for entity in &doc.paper {
                self.entity(entity, Mat::IDENTITY, None, None, 0)?;
            }
        }
        Ok(())
    }

    pub(super) fn reserve_spline_work(&mut self, work: u64) -> Result<(), DxfError> {
        self.spline_work += work;
        if self.spline_work > MAX_SPLINE_WORK {
            return Err(DxfError::LimitExceeded);
        }
        Ok(())
    }

    pub(super) fn curve_steps(&self, span: f64) -> usize {
        let per_turn = (self.max_edge as usize / 16).clamp(48, MAX_CURVE_STEPS);
        (span.abs() / std::f64::consts::TAU * per_turn as f64)
            .ceil()
            .clamp(2.0, MAX_CURVE_STEPS as f64) as usize
    }

    fn push(&mut self, p: Primitive) -> Result<(), DxfError> {
        if self.prims.len() >= MAX_SEGMENTS {
            return Err(DxfError::LimitExceeded);
        }
        self.prims.push(p);
        Ok(())
    }

    pub(super) fn seg(&mut self, a: [f64; 2], b: [f64; 2], ink: Ink) -> Result<(), DxfError> {
        if finite(a) && finite(b) {
            self.push(Primitive::Segment { a, b, ink })?;
        }
        Ok(())
    }

    pub(super) fn tri(&mut self, p: [[f64; 2]; 3], ink: Ink) -> Result<(), DxfError> {
        if finite(p[0]) && finite(p[1]) && finite(p[2]) {
            self.push(Primitive::Tri { p, ink })?;
        }
        Ok(())
    }

    pub(super) fn dot(&mut self, p: [f64; 2], ink: Ink) -> Result<(), DxfError> {
        if finite(p) {
            self.push(Primitive::Dot { p, ink })?;
        }
        Ok(())
    }

    fn entity(
        &mut self,
        e: &Entity,
        m: Mat,
        parent_layer: Option<&str>,
        inherited: Option<Ink>,
        depth: usize,
    ) -> Result<(), DxfError> {
        let c = e.common();
        let layer = if c.layer.is_empty() || (c.layer == "0" && parent_layer.is_some()) {
            parent_layer.unwrap_or("0")
        } else {
            c.layer.as_str()
        };
        if c.invisible || !self.tables.is_visible(layer) {
            return Ok(());
        }
        let ink = resolve_entity(c.color, self.tables.layer_color(layer), inherited);
        match e {
            Entity::Line { a, b, .. } => self.seg(m.apply(*a), m.apply(*b), ink),
            Entity::LwPolyline { verts, closed, extrusion, .. } => {
                self.polyline(verts, *closed, m.compose(ocs_to_wcs_2d(*extrusion)), ink)
            }
            Entity::Polyline { verts, closed, .. } => self.polyline(verts, *closed, m, ink),
            Entity::Circle { center, r, extrusion, .. } => {
                self.circle(*center, *r, m.compose(ocs_to_wcs_2d(*extrusion)), ink)
            }
            Entity::Arc { center, r, a0, a1, extrusion, .. } => {
                self.arc(*center, *r, *a0, *a1, m.compose(ocs_to_wcs_2d(*extrusion)), ink)
            }
            Entity::Ellipse { center, major, ratio, t0, t1, .. } => {
                self.ellipse(*center, *major, *ratio, [*t0, *t1], m, ink)
            }
            Entity::Spline { degree, knots, ctrl, weights, fit, .. } => {
                self.spline(*degree, knots, ctrl, weights, fit, m, ink)
            }
            Entity::Face { pts, .. } => self.face(pts, m, ink),
            Entity::Point { p, .. } => self.dot(m.apply(*p), ink),
            Entity::Insert {
                name, pos, scale, rot, cols, rows, col_space, row_space, extrusion, ..
            } => self.insert(
                name, *pos, *scale, *rot, *cols, *rows, *col_space, *row_space, layer, ink,
                m.compose(ocs_to_wcs_2d(*extrusion)), depth,
            ),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn insert(
        &mut self,
        name: &str,
        pos: [f64; 2],
        scale: [f64; 2],
        rot: f64,
        cols: u32,
        rows: u32,
        col_space: f64,
        row_space: f64,
        layer: &str,
        ink: Ink,
        m: Mat,
        depth: usize,
    ) -> Result<(), DxfError> {
        if depth >= MAX_INSERT_DEPTH
            || self.inserts >= MAX_INSERT_INSTANCES
            || !finite(pos)
            || !finite(scale)
            || !rot.is_finite()
            || !finite([col_space, row_space])
            || scale[0].abs() < 1e-12
            || scale[1].abs() < 1e-12
        {
            return Ok(());
        }
        let Some(block) = self.blocks.get(name).copied() else {
            return Ok(());
        };
        if self.stack.contains(&block.name.as_str()) || !finite(block.base) {
            return Ok(());
        }
        let root = m
            .compose(Mat::translate(pos[0], pos[1]))
            .compose(Mat::rotate(rot));
        self.stack.push(block.name.as_str());
        let grid_count = (rows * cols).min(MAX_INSERT_GRID);
        for i in 0..grid_count {
            if self.inserts >= MAX_INSERT_INSTANCES {
                break;
            }
            self.inserts += 1;
            let col = f64::from(i % cols);
            let row = f64::from(i / cols);
            let local = Mat::translate(col * col_space, row * row_space);
            let mat = root
                .compose(local)
                .compose(Mat::scale(scale[0], scale[1]))
                .compose(Mat::translate(-block.base[0], -block.base[1]));
            if !mat.is_finite() {
                continue;
            }
            // Cap child visits even when the blocks emit no primitives.
            self.expanded += block.entities.len();
            if self.expanded > MAX_EXPANDED_ENTITIES {
                return Err(DxfError::LimitExceeded);
            }
            for child in &block.entities {
                self.entity(child, mat, Some(layer), Some(ink), depth + 1)?;
            }
        }
        let _ = self.stack.pop();
        Ok(())
    }
}
