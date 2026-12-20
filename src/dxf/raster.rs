use super::bounds::View;
use super::color::{canvas_rgb, ink_rgb};
use super::geometry::Primitive;
use super::{CanvasStyle, ChannelOrder, DxfError};
use std::{
    collections::{HashMap, hash_map::Entry},
    ops::Range,
};

const MAX_RASTER_OPS: u64 = 64_000_000;
const INK_CONVERT_OPS: u64 = 1024;

type Pt = (f64, f64);

fn stroke_px(width: u32, height: u32) -> f64 {
    let edge = f64::from(width.max(height));
    (1.25 * (edge / 256.0).powf(0.35)).clamp(1.15, 2.5)
}

fn edge(a: Pt, b: Pt, c: Pt) -> f64 {
    (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
}

fn clipped_range(lo: f64, hi: f64, limit: i32) -> Range<i32> {
    let start = (lo.floor() as i32).clamp(0, limit);
    let end = (hi.ceil() as i32).saturating_add(1).clamp(0, limit);
    start..end
}

struct Raster<'a> {
    buf: &'a mut [u8],
    w: i32,
    h: i32,
    ops_left: u64,
}

impl Raster<'_> {
    fn reserve(&mut self, ops: u64) -> Result<(), DxfError> {
        self.ops_left = self.ops_left.checked_sub(ops).ok_or(DxfError::LimitExceeded)?;
        Ok(())
    }

    fn blend(&mut self, x: i32, y: i32, color: [u8; 3], alpha: f64) {
        let a = alpha.min(1.0);
        let idx = ((y * self.w + x) * 4) as usize;
        if a >= 1.0 {
            self.buf[idx] = color[0];
            self.buf[idx + 1] = color[1];
            self.buf[idx + 2] = color[2];
            return;
        }
        for (dst, src) in self.buf[idx..idx + 3].iter_mut().zip(color) {
            let value = f64::from(src) * a + f64::from(*dst) * (1.0 - a);
            *dst = value.round().clamp(0.0, 255.0) as u8;
        }
    }

    fn fill(&mut self, color: [u8; 3]) {
        for px in self.buf.as_chunks_mut::<4>().0 {
            px[0] = color[0];
            px[1] = color[1];
            px[2] = color[2];
            px[3] = 255;
        }
    }

    fn segment(&mut self, a: Pt, b: Pt, radius: f64, color: [u8; 3]) -> Result<(), DxfError> {
        if !a.0.is_finite() || !a.1.is_finite() || !b.0.is_finite() || !b.1.is_finite() {
            return Ok(());
        }
        let (ax, ay) = a;
        let (bx, by) = b;
        let dx = bx - ax;
        let dy = by - ay;
        let len = dx.hypot(dy);
        if !len.is_finite() {
            return Ok(());
        }
        if len < 1e-9 {
            return self.dot(a, radius, color);
        }
        let capture = radius + 0.5;
        let x_lo = ax.min(bx) - capture;
        let x_hi = ax.max(bx) + capture;
        if clipped_range(x_lo, x_hi, self.w).is_empty() {
            return Ok(());
        }
        let ys = clipped_range(ay.min(by) - capture, ay.max(by) + capture, self.h);
        // Charge the scanline setup too, including rows whose stroke misses the visible area.
        self.reserve(ys.len() as u64)?;
        let ux = dx / len;
        let uy = dy / len;
        for py in ys {
            let cy = f64::from(py) + 0.5;
            let (lo, hi) = if dy.abs() < 1e-6 {
                (x_lo, x_hi)
            } else {
                let xline = ax + dx * ((cy - ay) / dy);
                let half = capture / uy.abs();
                ((xline - half).max(x_lo), (xline + half).min(x_hi))
            };
            let xs = clipped_range(lo, hi, self.w);
            self.reserve(xs.len() as u64)?;
            for px in xs {
                let cx = f64::from(px) + 0.5;
                let along = ((cx - ax) * ux + (cy - ay) * uy).clamp(0.0, len);
                let dist = (cx - (ax + ux * along)).hypot(cy - (ay + uy * along));
                let cov = capture - dist;
                if cov > 0.0 {
                    self.blend(px, py, color, cov);
                }
            }
        }
        Ok(())
    }

    fn dot(&mut self, p: Pt, radius: f64, color: [u8; 3]) -> Result<(), DxfError> {
        if !p.0.is_finite() || !p.1.is_finite() {
            return Ok(());
        }
        let capture = radius + 0.5;
        let xs = clipped_range(p.0 - capture, p.0 + capture, self.w);
        let ys = clipped_range(p.1 - capture, p.1 + capture, self.h);
        self.reserve(xs.len() as u64 * ys.len() as u64)?;
        for y in ys {
            for x in xs.clone() {
                let dist = (f64::from(x) + 0.5 - p.0).hypot(f64::from(y) + 0.5 - p.1);
                let cov = capture - dist;
                if cov > 0.0 {
                    self.blend(x, y, color, cov);
                }
            }
        }
        Ok(())
    }

    fn reserve_triangles(&mut self, prims: &[Primitive], view: &View) -> Result<(), DxfError> {
        // Reject excessive fill work before touching the canvas.
        for prim in prims {
            if let Primitive::Tri { p, .. } = prim {
                let points = p.map(|point| view.map(point));
                if let Some((xs, ys, _)) = self.triangle_bounds(points) {
                    self.reserve(xs.len() as u64 * ys.len() as u64)?;
                }
            }
        }
        Ok(())
    }

    fn triangle_bounds(&self, p: [Pt; 3]) -> Option<(Range<i32>, Range<i32>, f64)> {
        if !p.iter().all(|q| q.0.is_finite() && q.1.is_finite()) {
            return None;
        }
        let area = edge(p[0], p[1], p[2]);
        if !area.is_finite() || area.abs() < 1e-9 {
            return None;
        }
        let min_x = p[0].0.min(p[1].0).min(p[2].0);
        let max_x = p[0].0.max(p[1].0).max(p[2].0);
        let min_y = p[0].1.min(p[1].1).min(p[2].1);
        let max_y = p[0].1.max(p[1].1).max(p[2].1);
        let xs = clipped_range(min_x - 1.0, max_x + 1.0, self.w);
        let ys = clipped_range(min_y - 1.0, max_y + 1.0, self.h);
        (!xs.is_empty() && !ys.is_empty()).then_some((xs, ys, area.signum()))
    }

    fn triangle(&mut self, p: [Pt; 3], color: [u8; 3], alpha: f64) {
        let Some((xs, ys, sign)) = self.triangle_bounds(p) else {
            return;
        };
        let l0 = sign / (p[1].0 - p[0].0).hypot(p[1].1 - p[0].1).max(1e-9);
        let l1 = sign / (p[2].0 - p[1].0).hypot(p[2].1 - p[1].1).max(1e-9);
        let l2 = sign / (p[0].0 - p[2].0).hypot(p[0].1 - p[2].1).max(1e-9);
        for py in ys {
            let cy = f64::from(py) + 0.5;
            for px in xs.clone() {
                let q = (f64::from(px) + 0.5, cy);
                let d0 = edge(p[0], p[1], q) * l0;
                let d1 = edge(p[1], p[2], q) * l1;
                let d2 = edge(p[2], p[0], q) * l2;
                let cov = d0.min(d1).min(d2) + 0.5;
                if cov > 0.0 {
                    self.blend(px, py, color, alpha * cov.min(1.0));
                }
            }
        }
    }
}

pub(super) fn render(
    prims: &[Primitive],
    view: &View,
    width: u32,
    height: u32,
    style: CanvasStyle,
    order: ChannelOrder,
) -> Result<Vec<u8>, DxfError> {
    let w = width.max(1);
    let h = height.max(1);
    let mut pixels = vec![0u8; (w as usize) * (h as usize) * 4];
    {
        let mut r = Raster {
            buf: &mut pixels,
            w: w as i32,
            h: h as i32,
            ops_left: MAX_RASTER_OPS,
        };
        r.reserve_triangles(prims, view)?;
        r.fill(canvas_rgb(style));
        let stroke = stroke_px(w, h);
        let radius = stroke * 0.5;
        let mut colors = HashMap::new();
        for prim in prims {
            let ink = match prim {
                Primitive::Segment { ink, .. }
                | Primitive::Tri { ink, .. }
                | Primitive::Dot { ink, .. } => *ink,
            };
            let rgb = match colors.entry(ink) {
                Entry::Occupied(entry) => *entry.get(),
                Entry::Vacant(entry) => {
                    r.reserve(INK_CONVERT_OPS)?;
                    *entry.insert(ink_rgb(ink, style))
                }
            };
            match prim {
                Primitive::Segment { a, b, .. } => {
                    r.segment(view.map(*a), view.map(*b), radius, rgb)?;
                }
                Primitive::Tri { p, .. } => {
                    let pts = [view.map(p[0]), view.map(p[1]), view.map(p[2])];
                    r.triangle(pts, rgb, 0.24);
                }
                Primitive::Dot { p, .. } => {
                    r.dot(view.map(*p), (stroke * 0.9).max(1.1), rgb)?;
                }
            }
        }
    }
    if matches!(order, ChannelOrder::Bgra) {
        for px in pixels.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
    }
    Ok(pixels)
}
