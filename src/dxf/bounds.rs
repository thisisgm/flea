use super::geometry::Primitive;
use super::MAX_RASTER_EDGE;

pub(super) struct Bounds {
    pub(super) min_x: f64,
    pub(super) min_y: f64,
    pub(super) max_x: f64,
    pub(super) max_y: f64,
}

fn push(xs: &mut Vec<f64>, ys: &mut Vec<f64>, p: [f64; 2]) {
    if p[0].is_finite() && p[1].is_finite() {
        xs.push(p[0]);
        ys.push(p[1]);
    }
}

fn robust(v: &[f64]) -> (f64, f64) {
    let full_min = v[0];
    let full_max = v[v.len() - 1];
    let core_min = v[((v.len() as f64 * 0.01).floor() as usize).min(v.len() - 1)];
    let core_max = v[((v.len() as f64 * 0.99).ceil() as usize).min(v.len() - 1)];
    let core_span = core_max - core_min;
    if core_span > 0.0 && full_max - full_min > core_span * 20.0 {
        let margin = core_span * 0.05;
        (core_min - margin, core_max + margin)
    } else {
        (full_min, full_max)
    }
}

impl Bounds {
    pub(super) fn compute(prims: &[Primitive]) -> Option<Self> {
        let mut xs = Vec::new();
        let mut ys = Vec::new();
        for prim in prims {
            match prim {
                Primitive::Segment { a, b, .. } => {
                    push(&mut xs, &mut ys, *a);
                    push(&mut xs, &mut ys, *b);
                }
                Primitive::Tri { p, .. } => {
                    for point in p {
                        push(&mut xs, &mut ys, *point);
                    }
                }
                Primitive::Dot { p, .. } => push(&mut xs, &mut ys, *p),
            }
        }
        if xs.is_empty() {
            return None;
        }
        xs.sort_by(f64::total_cmp);
        ys.sort_by(f64::total_cmp);
        let (mut min_x, mut max_x) = (xs[0], xs[xs.len() - 1]);
        let (mut min_y, mut max_y) = (ys[0], ys[ys.len() - 1]);
        if prims.len() >= 32 {
            let (rx0, rx1) = robust(&xs);
            let (ry0, ry1) = robust(&ys);
            min_x = rx0;
            max_x = rx1;
            min_y = ry0;
            max_y = ry1;
        }
        Some(Self { min_x, min_y, max_x, max_y })
    }
}

pub(super) struct View {
    scale: f64,
    mid: [f64; 2],
    center: [f64; 2],
}

impl View {
    pub(super) fn fit(b: &Bounds, width: u32, height: u32) -> Self {
        let w = f64::from(width);
        let h = f64::from(height);
        let sx = b.max_x - b.min_x;
        let sy = b.max_y - b.min_y;
        let uw = w * 0.9;
        let uh = h * 0.9;
        let scale = match (sx > 0.0, sy > 0.0) {
            (true, true) => (uw / sx).min(uh / sy),
            (true, false) => uw / sx,
            (false, true) => uh / sy,
            (false, false) => 1.0,
        };
        Self {
            scale,
            mid: [(b.min_x + b.max_x) * 0.5, (b.min_y + b.max_y) * 0.5],
            center: [w * 0.5, h * 0.5],
        }
    }

    pub(super) fn map(&self, p: [f64; 2]) -> (f64, f64) {
        (
            self.center[0] + (p[0] - self.mid[0]) * self.scale,
            self.center[1] - (p[1] - self.mid[1]) * self.scale,
        )
    }
}

pub(super) fn fit_box(b: &Bounds, max_edge: u32) -> (u32, u32) {
    let edge = f64::from(max_edge.clamp(1, MAX_RASTER_EDGE));
    let sx = b.max_x - b.min_x;
    let sy = b.max_y - b.min_y;
    let aspect = if sx > 0.0 && sy > 0.0 {
        (sx / sy).clamp(1.0 / 6.0, 6.0)
    } else if sx > 0.0 {
        6.0
    } else if sy > 0.0 {
        1.0 / 6.0
    } else {
        1.0
    };
    let (fw, fh) = if aspect >= 1.0 {
        (1.0, 1.0 / aspect)
    } else {
        (aspect, 1.0)
    };
    let w = (fw * edge).round().clamp(1.0, edge) as u32;
    let h = (fh * edge).round().clamp(1.0, edge) as u32;
    (w.max(1), h.max(1))
}
