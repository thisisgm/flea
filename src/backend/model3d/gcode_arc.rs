use super::{BTreeMap, Builder, Machine, Result};

const ARC_STEP_RADIANS: f64 = 0.08726646;
const MAX_ARC_SEGMENTS: usize = 16_384;

impl Machine {
    pub(super) fn arc(
        &mut self,
        model: &mut Builder,
        end: [f64; 3],
        extrusion: f64,
        w: &BTreeMap<u8, f64>,
        clockwise: bool,
    ) -> Result<()> {
        let [a, b, c] = self.plane;
        let start = self.position;
        let keys = b"IJK";
        let center = if let Some(&r) = w.get(&b'R') {
            let radius = r.abs() * self.unit;
            let dx = end[a] - start[a];
            let dy = end[b] - start[b];
            let chord = dx.hypot(dy);
            if chord == 0. || chord > radius * 2. {
                return Err("invalid G-code arc radius".into());
            }
            let height = (radius * radius - chord * chord / 4.).max(0.).sqrt();
            let sign = if clockwise == (r > 0.) { -1. } else { 1. };
            [
                (start[a] + end[a]) / 2. - sign * dy * height / chord,
                (start[b] + end[b]) / 2. + sign * dx * height / chord,
            ]
        } else {
            if !w.contains_key(&keys[a]) && !w.contains_key(&keys[b]) {
                return Err("G-code arc has no center".into());
            }
            [a, b].map(|axis| {
                if self.arc_absolute {
                    w.get(&keys[axis])
                        .map_or(start[axis], |v| v * self.unit + self.offset[axis])
                } else {
                    start[axis] + w.get(&keys[axis]).copied().unwrap_or(0.) * self.unit
                }
            })
        };
        let radius = (start[a] - center[0]).hypot(start[b] - center[1]);
        let end_radius = (end[a] - center[0]).hypot(end[b] - center[1]);
        if radius <= 0. || (radius - end_radius).abs() > 0.05f64.max(radius * 0.001) {
            return Err("inconsistent G-code arc".into());
        }
        let angle = (start[b] - center[1]).atan2(start[a] - center[0]);
        let mut sweep = ((end[b] - center[1]).atan2(end[a] - center[0]) - angle)
            .rem_euclid(std::f64::consts::TAU);
        if clockwise {
            sweep -= std::f64::consts::TAU
        } else if sweep == 0. {
            sweep = std::f64::consts::TAU
        }
        let count = (sweep.abs() * radius)
            .max(sweep.abs() / ARC_STEP_RADIANS)
            .ceil()
            .max(1.) as usize;
        if count > MAX_ARC_SEGMENTS || count > model.max_segments - model.segments.len() {
            return Err("G-code arc exceeds its bound".into());
        }
        if extrusion > 0. {
            self.layer(model, end[2])?
        }
        self.arc_layer = true;
        for i in 1..=count {
            let t = i as f64 / count as f64;
            let mut point = end;
            point[a] = center[0] + radius * (angle + sweep * t).cos();
            point[b] = center[1] + radius * (angle + sweep * t).sin();
            point[c] = start[c] + (end[c] - start[c]) * t;
            self.segment(
                model,
                if i == count { end } else { point },
                extrusion / count as f64,
            )?;
        }
        self.arc_layer = false;
        Ok(())
    }
}
