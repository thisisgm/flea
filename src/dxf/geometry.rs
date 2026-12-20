use super::color::{resolve_entity, Ink};
use super::entities::{Block, Document, Entity};
use super::tables::Tables;
use super::{DxfError, MAX_CURVE_STEPS, MAX_INSERT_DEPTH, MAX_SEGMENTS};
use std::collections::HashMap;

const COARSE_CURVE_EDGE: u32 = 768;
const COARSE_STEPS_PER_TURN: usize = 48;
const DEFAULT_EXTRUSION: [f64; 3] = [0.0, 0.0, 1.0];
const MAX_SPLINE_WORK: u64 = 16_000_000;
const MAX_INSERT_INSTANCES: u32 = 50_000;
const MAX_INSERT_GRID: u32 = 1024;
const MAX_EXPANDED: usize = 2_000_000;

pub(super) enum Primitive {
    Segment { a: [f64; 2], b: [f64; 2], ink: Ink },
    Tri { p: [[f64; 2]; 3], ink: Ink },
    Dot { p: [f64; 2], ink: Ink },
}

#[derive(Clone, Copy)]
pub(super) struct Mat([[f64; 4]; 3]);

impl Mat {
    const IDENTITY: Self = Self([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ]);

    fn translate([x, y, z]: [f64; 3]) -> Self {
        Self([
            [1.0, 0.0, 0.0, x],
            [0.0, 1.0, 0.0, y],
            [0.0, 0.0, 1.0, z],
        ])
    }

    fn rotate_z(angle: f64) -> Self {
        let (sin, cos) = angle.sin_cos();
        Self([
            [cos, -sin, 0.0, 0.0],
            [sin, cos, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ])
    }

    fn scale([x, y, z]: [f64; 3]) -> Self {
        Self([
            [x, 0.0, 0.0, 0.0],
            [0.0, y, 0.0, 0.0],
            [0.0, 0.0, z, 0.0],
        ])
    }

    fn mul(self, rhs: Self) -> Self {
        let [x, y, z] = rhs.0;
        Self(self.0.map(|[a, b, c, t]| {
            let mut row = std::array::from_fn(|j| a * x[j] + b * y[j] + c * z[j]);
            row[3] += t;
            row
        }))
    }

    fn with_ocs(self, extrusion: [f64; 3], elevation: f64) -> Self {
        if extrusion == DEFAULT_EXTRUSION && elevation == 0.0 {
            return self;
        }
        let mut basis = ocs_basis(extrusion);
        // Elevation translates along the local Z axis before projection.
        for row in &mut basis.0 {
            row[3] = elevation * row[2];
        }
        self.mul(basis)
    }

    fn is_finite(self) -> bool {
        self.0.iter().flatten().all(|v| v.is_finite())
    }

    pub(super) fn apply(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        let [r0, r1, _] = self.0;
        [
            r0[0] * x + r0[1] * y + r0[3],
            r1[0] * x + r1[1] * y + r1[3],
        ]
    }

    pub(super) fn apply3(&self, [x, y, z]: [f64; 3]) -> [f64; 2] {
        let [r0, r1, _] = self.0;
        [
            r0[0] * x + r0[1] * y + r0[2] * z + r0[3],
            r1[0] * x + r1[1] * y + r1[2] * z + r1[3],
        ]
    }
}

pub(super) fn extrusion_normal(extrusion: [f64; 3]) -> [f64; 3] {
    let [ex, ey, ez] = extrusion;
    if extrusion == DEFAULT_EXTRUSION || !finite(extrusion) {
        return DEFAULT_EXTRUSION;
    }
    let scale = ex.abs().max(ey.abs()).max(ez.abs());
    if scale == 0.0 {
        return DEFAULT_EXTRUSION;
    }
    let [x, y, z] = extrusion.map(|v| v / scale);
    let length = x.hypot(y).hypot(z);
    if scale * length < 1e-12 {
        return DEFAULT_EXTRUSION;
    }
    [x / length, y / length, z / length]
}

fn ocs_basis(extrusion: [f64; 3]) -> Mat {
    let [nx, ny, nz] = extrusion_normal(extrusion);
    // The arbitrary axis uses Y cross N near the poles and Z cross N elsewhere.
    let axis = if nx.abs() < 1.0 / 64.0 && ny.abs() < 1.0 / 64.0 {
        [nz, 0.0, -nx]
    } else {
        [-ny, nx, 0.0]
    };
    let length = axis[0].hypot(axis[1]).hypot(axis[2]);
    let [ax, ay, az] = axis.map(|v| v / length);
    // The columns are Ax, N cross Ax, and N.
    Mat([
        [ax, ny * az - nz * ay, nx, 0.0],
        [ay, nz * ax - nx * az, ny, 0.0],
        [az, nx * ay - ny * ax, nz, 0.0],
    ])
}

fn finite<const N: usize>(p: [f64; N]) -> bool {
    p.iter().all(|v| v.is_finite())
}

pub(super) fn flatten(doc: &Document, max_edge: u32) -> Result<Vec<Primitive>, DxfError> {
    flatten_attempts(doc, max_edge).0
}

pub(super) fn flatten_attempts(
    doc: &Document,
    max_edge: u32,
) -> (Result<Vec<Primitive>, DxfError>, u8) {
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
        can_coarsen: false,
        stack: Vec::new(),
    };
    let result = f.flatten_entities(doc);
    let (result, attempts) = if max_edge > COARSE_CURVE_EDGE
        && f.can_coarsen
        && matches!(result, Err(StopReason::SegmentCap))
    {
        f.prims.clear();
        f.inserts = 0;
        f.stack.clear();
        f.max_edge = COARSE_CURVE_EDGE;
        // Both attempts draw from the same flatten and spline work budgets.
        (f.flatten_entities(doc), 2)
    } else {
        (result, 1)
    };
    (result.map(|()| f.prims).map_err(|_| DxfError::LimitExceeded), attempts)
}

pub(super) enum StopReason {
    SegmentCap,
    NonRetryable,
}

pub(super) struct Flattener<'a> {
    tables: &'a Tables,
    blocks: HashMap<&'a str, &'a Block>,
    prims: Vec<Primitive>,
    inserts: u32,
    expanded: usize,
    spline_work: u64,
    max_edge: u32,
    can_coarsen: bool,
    stack: Vec<*const Block>,
}

impl<'a> Flattener<'a> {
    fn flatten_entities(&mut self, doc: &Document) -> Result<(), StopReason> {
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

    pub(super) fn charge_work(&mut self, units: usize) -> Result<(), StopReason> {
        self.expanded = self.expanded.saturating_add(units);
        if self.expanded > MAX_EXPANDED {
            return Err(StopReason::NonRetryable);
        }
        Ok(())
    }

    pub(super) fn reserve_spline_work(&mut self, work: u64) -> Result<(), StopReason> {
        self.spline_work += work;
        if self.spline_work > MAX_SPLINE_WORK {
            return Err(StopReason::NonRetryable);
        }
        Ok(())
    }

    pub(super) fn curve_steps(&mut self, span: f64) -> usize {
        let per_turn = (self.max_edge as usize / 16).clamp(COARSE_STEPS_PER_TURN, MAX_CURVE_STEPS);
        let turns = span.abs() / std::f64::consts::TAU;
        let steps_at = |density: usize| {
            (turns * density as f64).ceil().clamp(2.0, MAX_CURVE_STEPS as f64) as usize
        };
        let steps = steps_at(per_turn);
        self.can_coarsen = self.can_coarsen
            || (per_turn > COARSE_STEPS_PER_TURN && steps > steps_at(COARSE_STEPS_PER_TURN));
        steps
    }

    fn push(&mut self, p: Primitive) -> Result<(), StopReason> {
        if self.prims.len() >= MAX_SEGMENTS {
            return Err(StopReason::SegmentCap);
        }
        self.prims.push(p);
        Ok(())
    }

    pub(super) fn seg(&mut self, a: [f64; 2], b: [f64; 2], ink: Ink) -> Result<(), StopReason> {
        self.charge_work(1)?;
        if finite(a) && finite(b) {
            self.push(Primitive::Segment { a, b, ink })?;
        }
        Ok(())
    }

    pub(super) fn tri(&mut self, p: [[f64; 2]; 3], ink: Ink) -> Result<(), StopReason> {
        self.charge_work(1)?;
        if finite(p[0]) && finite(p[1]) && finite(p[2]) {
            self.push(Primitive::Tri { p, ink })?;
        }
        Ok(())
    }

    pub(super) fn dot(&mut self, p: [f64; 2], ink: Ink) -> Result<(), StopReason> {
        self.charge_work(1)?;
        if finite(p) {
            self.push(Primitive::Dot { p, ink })?;
        }
        Ok(())
    }

    fn entity(
        &mut self,
        e: &Entity,
        m: Mat,
        parent_layer: Option<(bool, Ink)>,
        inherited: Option<Ink>,
        depth: usize,
    ) -> Result<(), StopReason> {
        let c = e.common();
        let layer_style = if c.layer.is_empty() || (c.layer == "0" && parent_layer.is_some()) {
            parent_layer.unwrap_or_else(|| self.tables.layer_style("0"))
        } else {
            self.charge_work(c.layer.len() / 64)?;
            self.tables.layer_style(c.layer.as_str())
        };
        if c.invisible || !layer_style.0 {
            return Ok(());
        }
        let ink = resolve_entity(c.color, layer_style.1, inherited);
        match e {
            Entity::Line { a, b, .. } => self.seg(m.apply3(*a), m.apply3(*b), ink),
            Entity::LwPolyline { verts, closed, elevation, extrusion, .. } => {
                self.polyline(verts, *closed, m.with_ocs(*extrusion, *elevation), ink)
            }
            Entity::Polyline { verts, closed, extrusion, .. } => {
                self.polyline(verts, *closed, m.with_ocs(*extrusion, 0.0), ink)
            }
            Entity::Circle { center, z, r, extrusion, .. } => {
                self.circle(*center, *r, m.with_ocs(*extrusion, *z), ink)
            }
            Entity::Arc { center, z, r, a0, a1, extrusion, .. } => {
                self.arc(*center, *r, *a0, *a1, m.with_ocs(*extrusion, *z), ink)
            }
            Entity::Ellipse { center, major, extrusion, ratio, t0, t1, .. } => {
                self.ellipse(*center, *major, *extrusion, *ratio, [*t0, *t1], m, ink)
            }
            Entity::Spline { degree, knots, ctrl, weights, fit, .. } => {
                self.spline(*degree, knots, ctrl, weights, fit, m, ink)
            }
            Entity::Face { pts, extrusion, .. } => {
                self.face(pts, extrusion.map_or(m, |normal| m.with_ocs(normal, 0.0)), ink)
            }
            Entity::Point { p, .. } => self.dot(m.apply3(*p), ink),
            Entity::Insert {
                name, pos, scale, rot, cols, rows, col_space, row_space, extrusion, ..
            } => self.insert(
                name, *pos, *scale, *rot, *cols, *rows, *col_space, *row_space, layer_style, ink,
                m.with_ocs(*extrusion, 0.0), depth,
            ),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn insert(
        &mut self,
        name: &str,
        pos: [f64; 3],
        scale: [f64; 3],
        rot: f64,
        cols: u32,
        rows: u32,
        col_space: f64,
        row_space: f64,
        layer_style: (bool, Ink),
        ink: Ink,
        m: Mat,
        depth: usize,
    ) -> Result<(), StopReason> {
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
        self.charge_work(name.len() / 64)?;
        let Some(block) = self.blocks.get(name).copied() else {
            return Ok(());
        };
        let block_ptr = std::ptr::from_ref(block);
        if self.stack.contains(&block_ptr) || !finite(block.base) {
            return Ok(());
        }
        let root = m.mul(Mat::translate(pos)).mul(Mat::rotate_z(rot));
        let scale = Mat::scale(scale);
        let base = Mat::translate(block.base.map(|v| -v));
        self.stack.push(block_ptr);
        let grid_count = (rows * cols).min(MAX_INSERT_GRID);
        for i in 0..grid_count {
            if self.inserts >= MAX_INSERT_INSTANCES {
                break;
            }
            self.inserts += 1;
            let col = f64::from(i % cols);
            let row = f64::from(i / cols);
            let local = Mat::translate([col * col_space, row * row_space, 0.0]);
            let mat = root.mul(local).mul(scale).mul(base);
            if !mat.is_finite() {
                continue;
            }
            // Cap child visits even when the blocks emit no primitives.
            self.charge_work(block.entities.len())?;
            for child in &block.entities {
                self.entity(child, mat, Some(layer_style), Some(ink), depth + 1)?;
            }
        }
        let _ = self.stack.pop();
        Ok(())
    }
}
