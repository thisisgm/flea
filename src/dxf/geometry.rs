use super::color::{resolve_entity, Ink};
use super::entities::{Block, Document, Entity};
use super::tables::Tables;
use super::{DxfError, MAX_SEGMENTS};
use std::collections::HashMap;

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
    fn identity() -> Self {
        Self { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 }
    }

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

    pub(super) fn apply(self, p: [f64; 2]) -> [f64; 2] {
        [
            self.a * p[0] + self.c * p[1] + self.e,
            self.b * p[0] + self.d * p[1] + self.f,
        ]
    }
}

fn finite(p: [f64; 2]) -> bool {
    p[0].is_finite() && p[1].is_finite()
}

fn model_nonempty(doc: &Document) -> bool {
    doc.model.iter().any(|e| {
        let c = e.common();
        let layer = if c.layer.is_empty() {
            "0"
        } else {
            c.layer.as_str()
        };
        doc.tables.is_visible(layer)
    })
}

pub(super) fn flatten(doc: &Document) -> Result<Vec<Primitive>, DxfError> {
    let entities = if model_nonempty(doc) {
        &doc.model
    } else {
        &doc.paper
    };
    if entities.is_empty() {
        return Ok(Vec::new());
    }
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
        stack: Vec::new(),
    };
    for entity in entities {
        f.entity(entity, Mat::identity(), None, None, 0)?;
    }
    Ok(f.prims)
}

pub(super) struct Flattener<'a> {
    pub(super) tables: &'a Tables,
    pub(super) blocks: HashMap<&'a str, &'a Block>,
    pub(super) prims: Vec<Primitive>,
    pub(super) inserts: u32,
    pub(super) stack: Vec<String>,
}

impl Flattener<'_> {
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

    pub(super) fn entity(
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
        if !self.tables.is_visible(layer) {
            return Ok(());
        }
        let ink = resolve_entity(c.color, self.tables.layer_color(layer), inherited);
        match e {
            Entity::Line { a, b, .. } => self.seg(m.apply(*a), m.apply(*b), ink),
            Entity::LwPolyline { verts, closed, .. }
            | Entity::Polyline { verts, closed, .. } => {
                self.polyline(verts, *closed, m, ink)
            }
            Entity::Circle { center, r, .. } => self.circle(*center, *r, m, ink),
            Entity::Arc { center, r, a0, a1, .. } => {
                self.arc(*center, *r, *a0, *a1, m, ink)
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
                name, pos, scale, rot, cols, rows, col_space, row_space, ..
            } => self.insert(
                name, *pos, *scale, *rot, *cols, *rows, *col_space, *row_space, layer, ink, m,
                depth,
            ),
        }
    }
}
