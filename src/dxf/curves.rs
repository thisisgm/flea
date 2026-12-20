use super::color::Ink;
use super::entities::Vertex;
use super::geometry::{Flattener, Mat, StopReason};

const MAX_SPLINE_STEPS: usize = 1024;

fn bspline_point(
    p: usize,
    k: usize,
    knots: &[f64],
    ctrl: &[[f64; 3]],
    weights: &[f64],
    t: f64,
) -> Option<[f64; 3]> {
    let n = ctrl.len();
    let mut d = [[0.0f64; 4]; 65];
    for (j, slot) in d.iter_mut().enumerate().take(p + 1) {
        let idx = k - p + j;
        let w = if weights.len() == n { weights[idx] } else { 1.0 };
        let [x, y, z] = ctrl[idx].map(|v| v * w);
        *slot = [x, y, z, w];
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
            d[j] = std::array::from_fn(|axis| (1.0 - alpha) * prev[axis] + alpha * cur[axis]);
            j -= 1;
        }
    }
    let [x, y, z, w] = d[p];
    if w.abs() < 1e-15 {
        return None;
    }
    Some([x / w, y / w, z / w])
}

impl Flattener<'_> {
    pub(super) fn polyline(
        &mut self,
        verts: &[Vertex],
        closed: bool,
        m: Mat,
        ink: Ink,
    ) -> Result<(), StopReason> {
        if verts.is_empty() {
            return Ok(());
        }
        if verts.len() == 1 {
            self.charge_work(1)?;
            let Vertex { x, y, z, .. } = verts[0];
            return self.dot(m.apply3([x, y, z]), ink);
        }
        let count = if closed { verts.len() } else { verts.len() - 1 };
        for (i, &v0) in verts.iter().enumerate().take(count) {
            self.charge_work(1)?;
            let v1 = verts[(i + 1) % verts.len()];
            let p0 = [v0.x, v0.y, v0.z];
            let p1 = [v1.x, v1.y, v1.z];
            if !v0.bulge.is_finite() || v0.bulge.abs() < 1e-9 {
                self.seg(m.apply3(p0), m.apply3(p1), ink)?;
            } else {
                self.bulge(p0, p1, v0.bulge, m, ink)?;
            }
        }
        Ok(())
    }

    fn bulge(
        &mut self,
        p0: [f64; 3],
        p1: [f64; 3],
        bulge: f64,
        m: Mat,
        ink: Ink,
    ) -> Result<(), StopReason> {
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
        let mut prev = m.apply3(p0);
        for i in 1..=steps {
            let fraction = i as f64 / steps as f64;
            let a = a0 + theta * fraction;
            let point = if i == steps {
                p1
            } else {
                [
                    cx + radius * a.cos(),
                    cy + radius * a.sin(),
                    p0[2] * (1.0 - fraction) + p1[2] * fraction,
                ]
            };
            let cur = m.apply3(point);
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
        ctrl: &[[f64; 3]],
        weights: &[f64],
        fit: &[[f64; 3]],
        m: Mat,
        ink: Ink,
    ) -> Result<(), StopReason> {
        let p = degree;
        let n = ctrl.len();
        let valid_knots = knots.len() == n + p + 1 && {
            // Reserve both validation passes and both span traversals before scanning.
            self.reserve_spline_work(4 * knots.len() as u64)?;
            knots.iter().all(|u| u.is_finite()) && knots.windows(2).all(|w| w[0] <= w[1])
        };
        if (1..=64).contains(&p) && n > p && valid_knots {
            let (u0, u1) = (knots[p], knots[n]);
            if u1 > u0 {
                let spans = (p..n).filter(|&k| knots[k] < knots[k + 1]);
                let count = spans.clone().count();
                // Keep interior sampling on nonlinear spans, bounded by the global segment cap.
                let steps = if p == 1 {
                    1
                } else {
                    (MAX_SPLINE_STEPS / count).clamp(2, (p * 8).min(32))
                };
                let work = ((p * p) as u64).max(1);
                let mut sampled = false;
                for k in spans {
                    let lo = knots[k];
                    let hi = knots[k + 1];
                    // The span index keeps each endpoint on its own side of repeated knots.
                    self.reserve_spline_work(work)?;
                    let mut previous = bspline_point(p, k, knots, ctrl, weights, lo);
                    for i in 1..=steps {
                        let fraction = i as f64 / steps as f64;
                        let t = lo * (1.0 - fraction) + hi * fraction;
                        self.reserve_spline_work(work)?;
                        let current = bspline_point(p, k, knots, ctrl, weights, t);
                        if let (Some(a), Some(b)) = (previous, current) {
                            self.seg(m.apply3(a), m.apply3(b), ink)?;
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
        let pts: &[[f64; 3]] = if fit.len() >= 2 {
            fit
        } else if ctrl.len() >= 2 {
            ctrl
        } else {
            return Ok(());
        };
        for w in pts.windows(2) {
            self.seg(m.apply3(w[0]), m.apply3(w[1]), ink)?;
        }
        Ok(())
    }
}
