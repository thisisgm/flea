use super::color::Ink;
use super::entities::Vertex;
use super::geometry::{Flattener, Mat};
use super::DxfError;

const MAX_SPLINE_STEPS: usize = 1024;

fn bspline_point(
    p: usize,
    k: usize,
    knots: &[f64],
    ctrl: &[[f64; 2]],
    weights: &[f64],
    t: f64,
) -> Option<[f64; 2]> {
    let n = ctrl.len();
    let mut d = [[0.0f64; 3]; 65];
    for (j, slot) in d.iter_mut().enumerate().take(p + 1) {
        let idx = k - p + j;
        let w = if weights.len() == n { weights[idx] } else { 1.0 };
        *slot = [ctrl[idx][0] * w, ctrl[idx][1] * w, w];
    }
    for r in 1..=p {
        let mut j = p;
        while j >= r {
            let i = k - p + j;
            let denom = knots[i + p + 1 - r] - knots[i];
            let alpha = if denom == 0.0 {
                0.0
            } else {
                (t - knots[i]) / denom
            };
            let prev = d[j - 1];
            let cur = d[j];
            d[j] = [
                (1.0 - alpha) * prev[0] + alpha * cur[0],
                (1.0 - alpha) * prev[1] + alpha * cur[1],
                (1.0 - alpha) * prev[2] + alpha * cur[2],
            ];
            j -= 1;
        }
    }
    let w = d[p][2];
    if w.abs() < 1e-15 {
        return None;
    }
    Some([d[p][0] / w, d[p][1] / w])
}

impl Flattener<'_> {
    pub(super) fn polyline(
        &mut self,
        verts: &[Vertex],
        closed: bool,
        m: Mat,
        ink: Ink,
    ) -> Result<(), DxfError> {
        if verts.is_empty() {
            return Ok(());
        }
        if verts.len() == 1 {
            return self.dot(m.apply([verts[0].x, verts[0].y]), ink);
        }
        let count = if closed { verts.len() } else { verts.len() - 1 };
        for (i, &v0) in verts.iter().enumerate().take(count) {
            let v1 = verts[(i + 1) % verts.len()];
            let p0 = [v0.x, v0.y];
            let p1 = [v1.x, v1.y];
            if !v0.bulge.is_finite() || v0.bulge.abs() < 1e-9 {
                self.seg(m.apply(p0), m.apply(p1), ink)?;
            } else {
                self.bulge(p0, p1, v0.bulge, m, ink)?;
            }
        }
        Ok(())
    }

    fn bulge(
        &mut self,
        p0: [f64; 2],
        p1: [f64; 2],
        bulge: f64,
        m: Mat,
        ink: Ink,
    ) -> Result<(), DxfError> {
        let dx = p1[0] - p0[0];
        let dy = p1[1] - p0[1];
        let chord = dx.hypot(dy);
        if !chord.is_finite() || chord < 1e-12 {
            return Ok(());
        }
        let theta = 4.0 * bulge.atan();
        let off = chord * (1.0 - bulge * bulge) / (4.0 * bulge);
        let mx = (p0[0] + p1[0]) * 0.5;
        let my = (p0[1] + p1[1]) * 0.5;
        let cx = mx - dy / chord * off;
        let cy = my + dx / chord * off;
        let radius = (p0[0] - cx).hypot(p0[1] - cy);
        let a0 = (p0[1] - cy).atan2(p0[0] - cx);
        let steps = self.curve_steps(theta);
        let mut prev = m.apply(p0);
        for i in 1..=steps {
            let a = a0 + theta * (i as f64 / steps as f64);
            let point = if i == steps {
                p1
            } else {
                [cx + radius * a.cos(), cy + radius * a.sin()]
            };
            let cur = m.apply(point);
            self.seg(prev, cur, ink)?;
            prev = cur;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn spline(
        &mut self,
        degree: usize,
        knots: &[f64],
        ctrl: &[[f64; 2]],
        weights: &[f64],
        fit: &[[f64; 2]],
        m: Mat,
        ink: Ink,
    ) -> Result<(), DxfError> {
        let p = degree;
        let n = ctrl.len();
        let valid_knots = knots.len() == n + p + 1
            && knots.iter().all(|u| u.is_finite())
            && knots.windows(2).all(|w| w[0] <= w[1]);
        if (1..=64).contains(&p) && n > p && valid_knots {
            let (u0, u1) = (knots[p], knots[n]);
            if u1 > u0 {
                let wts: &[f64] = if weights.len() == n
                    && weights.iter().all(|w| w.is_finite() && *w > 0.0)
                {
                    weights
                } else {
                    &[]
                };
                let spans = (p..n).filter(|&k| knots[k] < knots[k + 1]);
                let count = spans.clone().count();
                // Keep interior sampling on nonlinear spans, bounded by the global segment cap.
                let steps = if p == 1 {
                    1
                } else {
                    (MAX_SPLINE_STEPS / count).clamp(2, (p * 8).min(32))
                };
                let mut sampled = false;
                for k in spans {
                    let lo = knots[k];
                    let hi = knots[k + 1];
                    // The span index keeps each endpoint on its own side of repeated knots.
                    let mut previous = bspline_point(p, k, knots, ctrl, wts, lo);
                    for i in 1..=steps {
                        let fraction = i as f64 / steps as f64;
                        let t = lo * (1.0 - fraction) + hi * fraction;
                        let current = bspline_point(p, k, knots, ctrl, wts, t);
                        if let (Some(a), Some(b)) = (previous, current) {
                            self.seg(m.apply(a), m.apply(b), ink)?;
                            sampled = true;
                        }
                        previous = current;
                    }
                }
                if sampled {
                    return Ok(());
                }
            }
        }
        let pts: &[[f64; 2]] = if fit.len() >= 2 {
            fit
        } else if ctrl.len() >= 2 {
            ctrl
        } else {
            return Ok(());
        };
        for w in pts.windows(2) {
            self.seg(m.apply(w[0]), m.apply(w[1]), ink)?;
        }
        Ok(())
    }
}
