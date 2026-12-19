use super::bounds::View;
use super::color::{canvas_rgb, ink_rgb};
use super::geometry::Primitive;
use super::{CanvasStyle, ChannelOrder};

type Pt = (f64, f64);

fn stroke_px(width: u32, height: u32) -> f64 {
    let edge = f64::from(width.max(height));
    (1.25 * (edge / 256.0).powf(0.35)).clamp(1.15, 2.5)
}

fn edge(a: Pt, b: Pt, c: Pt) -> f64 {
    (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
}

struct Raster<'a> {
    buf: &'a mut [u8],
    w: i32,
    h: i32,
}

impl Raster<'_> {
    fn blend(&mut self, x: i32, y: i32, color: [u8; 3], alpha: f64) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h || alpha <= 0.0 {
            return;
        }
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

    fn segment(&mut self, a: Pt, b: Pt, radius: f64, color: [u8; 3], alpha: f64) {
        if !a.0.is_finite() || !a.1.is_finite() || !b.0.is_finite() || !b.1.is_finite() {
            return;
        }
        let (ax, ay) = a;
        let (bx, by) = b;
        let dx = bx - ax;
        let dy = by - ay;
        let len = dx.hypot(dy);
        let capture = radius + 0.5;
        let x_lo = ax.min(bx) - capture;
        let x_hi = ax.max(bx) + capture;
        let y0 = ((ay.min(by) - capture).floor() as i32).max(0);
        let y1 = ((ay.max(by) + capture).ceil() as i32).min(self.h - 1);
        for py in y0..=y1 {
            let cy = f64::from(py) + 0.5;
            let (mut ix0, mut ix1) = if len < 1e-9 || dy.abs() < 1e-6 {
                (x_lo.floor() as i32, x_hi.ceil() as i32)
            } else {
                let t = (cy - ay) / dy;
                let xline = ax + dx * t;
                let hx = capture * len / dy.abs();
                (
                    (xline - hx).max(x_lo).floor() as i32,
                    (xline + hx).min(x_hi).ceil() as i32,
                )
            };
            ix0 = ix0.max(0);
            ix1 = ix1.min(self.w - 1);
            for px in ix0..=ix1 {
                let cx = f64::from(px) + 0.5;
                let dist = if len < 1e-9 {
                    (cx - ax).hypot(cy - ay)
                } else {
                    let t = (((cx - ax) * dx + (cy - ay) * dy) / (len * len)).clamp(0.0, 1.0);
                    (cx - (ax + dx * t)).hypot(cy - (ay + dy * t))
                };
                let cov = (radius + 0.5 - dist).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend(px, py, color, alpha * cov);
                }
            }
        }
    }

    fn triangle(&mut self, p: [Pt; 3], color: [u8; 3], alpha: f64) {
        if !p.iter().all(|q| q.0.is_finite() && q.1.is_finite()) {
            return;
        }
        let area = edge(p[0], p[1], p[2]);
        if area.abs() < 1e-9 {
            return;
        }
        let sign = if area > 0.0 { 1.0 } else { -1.0 };
        let min_x = p[0].0.min(p[1].0).min(p[2].0);
        let max_x = p[0].0.max(p[1].0).max(p[2].0);
        let min_y = p[0].1.min(p[1].1).min(p[2].1);
        let max_y = p[0].1.max(p[1].1).max(p[2].1);
        let l0 = (p[1].0 - p[0].0).hypot(p[1].1 - p[0].1).max(1e-9);
        let l1 = (p[2].0 - p[1].0).hypot(p[2].1 - p[1].1).max(1e-9);
        let l2 = (p[0].0 - p[2].0).hypot(p[0].1 - p[2].1).max(1e-9);
        let x0 = ((min_x - 1.0).floor() as i32).max(0);
        let x1 = ((max_x + 1.0).ceil() as i32).min(self.w - 1);
        let y0 = ((min_y - 1.0).floor() as i32).max(0);
        let y1 = ((max_y + 1.0).ceil() as i32).min(self.h - 1);
        for py in y0..=y1 {
            let cy = f64::from(py) + 0.5;
            for px in x0..=x1 {
                let q = (f64::from(px) + 0.5, cy);
                let d0 = sign * edge(p[0], p[1], q) / l0;
                let d1 = sign * edge(p[1], p[2], q) / l1;
                let d2 = sign * edge(p[2], p[0], q) / l2;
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
) -> Vec<u8> {
    let w = width.max(1);
    let h = height.max(1);
    let mut pixels = vec![0u8; (w as usize) * (h as usize) * 4];
    {
        let mut r = Raster {
            buf: &mut pixels,
            w: w as i32,
            h: h as i32,
        };
        r.fill(canvas_rgb(style));
        let stroke = stroke_px(w, h);
        let radius = stroke * 0.5;
        for prim in prims {
            match prim {
                Primitive::Segment { a, b, ink } => {
                    let color = ink_rgb(*ink, style);
                    r.segment(view.map(*a), view.map(*b), radius, color, 1.0);
                }
                Primitive::Tri { p, ink } => {
                    let color = ink_rgb(*ink, style);
                    let pts = [view.map(p[0]), view.map(p[1]), view.map(p[2])];
                    r.triangle(pts, color, 0.24);
                }
                Primitive::Dot { p, ink } => {
                    let color = ink_rgb(*ink, style);
                    let q = view.map(*p);
                    r.segment(q, q, (stroke * 0.9).max(1.1), color, 1.0);
                }
            }
        }
    }
    if matches!(order, ChannelOrder::Bgra) {
        for px in pixels.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
    }
    pixels
}
