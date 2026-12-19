use super::color::Ink;
use super::geometry::{Flattener, Mat};
use super::{DxfError, MAX_CURVE_STEPS, MAX_INSERT_DEPTH};

const MAX_INSERT_INSTANCES: u32 = 1024;

impl Flattener<'_> {
    fn sample<F: Fn(f64) -> [f64; 2]>(
        &mut self,
        f: F,
        t0: f64,
        t1: f64,
        m: Mat,
        ink: Ink,
    ) -> Result<(), DxfError> {
        let span = (t1 - t0).abs();
        let steps = (span / (std::f64::consts::PI / 24.0))
            .ceil()
            .clamp(2.0, MAX_CURVE_STEPS as f64) as usize;
        let mut prev = m.apply(f(t0));
        for i in 1..=steps {
            let t = t0 + (t1 - t0) * (i as f64 / steps as f64);
            let cur = m.apply(f(t));
            self.seg(prev, cur, ink)?;
            prev = cur;
        }
        Ok(())
    }

    pub(super) fn circle(&mut self, center: [f64; 2], r: f64, m: Mat, ink: Ink) -> Result<(), DxfError> {
        if !r.is_finite() || r <= 0.0 {
            return Ok(());
        }
        self.sample(
            |t| [center[0] + r * t.cos(), center[1] + r * t.sin()],
            0.0,
            std::f64::consts::TAU,
            m,
            ink,
        )
    }

    pub(super) fn arc(
        &mut self,
        center: [f64; 2],
        r: f64,
        a0: f64,
        a1: f64,
        m: Mat,
        ink: Ink,
    ) -> Result<(), DxfError> {
        if !r.is_finite() || r <= 0.0 || !a0.is_finite() || !a1.is_finite() {
            return Ok(());
        }
        let mut span = (a1 - a0).rem_euclid(std::f64::consts::TAU);
        if span <= 1e-12 {
            span = std::f64::consts::TAU;
        }
        self.sample(
            |t| [center[0] + r * t.cos(), center[1] + r * t.sin()],
            a0,
            a0 + span,
            m,
            ink,
        )
    }

    pub(super) fn ellipse(
        &mut self,
        center: [f64; 2],
        major: [f64; 2],
        ratio: f64,
        range: [f64; 2],
        m: Mat,
        ink: Ink,
    ) -> Result<(), DxfError> {
        let [t0, t1] = range;
        if !ratio.is_finite() || !t0.is_finite() || !t1.is_finite() {
            return Ok(());
        }
        let minor = [-major[1] * ratio, major[0] * ratio];
        let mut span = (t1 - t0).rem_euclid(std::f64::consts::TAU);
        if span <= 1e-12 {
            span = std::f64::consts::TAU;
        }
        self.sample(
            |t| {
                [
                    center[0] + major[0] * t.cos() + minor[0] * t.sin(),
                    center[1] + major[1] * t.cos() + minor[1] * t.sin(),
                ]
            },
            t0,
            t0 + span,
            m,
            ink,
        )
    }

    pub(super) fn face(&mut self, pts: &[[f64; 2]; 4], m: Mat, ink: Ink) -> Result<(), DxfError> {
        let tp = [m.apply(pts[0]), m.apply(pts[1]), m.apply(pts[2]), m.apply(pts[3])];
        let quad = (pts[2][0] - pts[3][0]).abs() > 1e-12
            || (pts[2][1] - pts[3][1]).abs() > 1e-12;
        self.tri([tp[0], tp[1], tp[2]], ink)?;
        if quad {
            self.tri([tp[0], tp[2], tp[3]], ink)?;
        }
        let edges = if quad { 4 } else { 3 };
        let mut i = 0;
        while i < edges {
            self.seg(tp[i], tp[(i + 1) % edges], ink)?;
            i += 1;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn insert(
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
        if depth >= MAX_INSERT_DEPTH || self.stack.iter().any(|s| s.as_str() == name) {
            return Ok(());
        }
        let Some(block) = self.blocks.get(name).copied() else {
            return Ok(());
        };
        if scale[0].abs() < 1e-12 || scale[1].abs() < 1e-12 {
            return Ok(());
        }
        let root = m
            .compose(Mat::translate(pos[0], pos[1]))
            .compose(Mat::rotate(rot));
        self.stack.push(name.to_string());
        'grid: for r in 0..rows {
            for c in 0..cols {
                if self.inserts >= MAX_INSERT_INSTANCES {
                    break 'grid;
                }
                self.inserts += 1;
                let local = Mat::translate(f64::from(c) * col_space, f64::from(r) * row_space);
                let mat = root
                    .compose(local)
                    .compose(Mat::scale(scale[0], scale[1]))
                    .compose(Mat::translate(-block.base[0], -block.base[1]));
                for child in &block.entities {
                    self.entity(child, mat, Some(layer), Some(ink), depth + 1)?;
                }
            }
        }
        let _ = self.stack.pop();
        Ok(())
    }
}
