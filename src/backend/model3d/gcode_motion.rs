use super::super::limits::*;
use super::super::Segment;
use super::{Builder, Layer, Result};
use std::collections::BTreeMap;

const LAYER_EPSILON_MM: f64 = 0.0001;
const MAX_TOOLS: f64 = 256.;

pub(super) struct Machine {
    pub(super) position: [f64; 3],
    offset: [f64; 3],
    extruders: BTreeMap<u16, f64>,
    tool: u16,
    relative: bool,
    relative_e: bool,
    arc_absolute: bool,
    plane: [usize; 3],
    unit: f64,
    feed: f64,
    motion: Option<u32>,
    last_extrusion: usize,
    arc_layer: bool,
}

impl Default for Machine {
    fn default() -> Self {
        Self {
            position: [0.; 3],
            offset: [0.; 3],
            extruders: BTreeMap::new(),
            tool: 0,
            relative: false,
            relative_e: false,
            arc_absolute: false,
            plane: [0, 1, 2],
            unit: 1.,
            feed: 0.,
            motion: None,
            last_extrusion: 0,
            arc_layer: false,
        }
    }
}

#[path = "gcode_arc.rs"]
mod arc;
#[path = "gcode_words.rs"]
mod lexer;
use lexer::{command_source, words};

impl Machine {
    fn layer(&self, model: &mut Builder, z: f64) -> Result<()> {
        if model
            .layers
            .last()
            .is_some_and(|l| (f64::from(l.z_mm) - z).abs() <= LAYER_EPSILON_MM)
        {
            return Ok(());
        }
        if model.layers.len() >= MAX_LAYERS {
            return Err("too many toolpath layers".into());
        }
        let first = self.last_extrusion;
        if let Some(layer) = model.layers.last_mut() {
            layer.segment_count = (first - layer.first_segment as usize) as u32
        }
        model.layers.push(Layer {
            z_mm: z as f32,
            first_segment: first as u32,
            segment_count: 0,
        });
        Ok(())
    }

    fn segment(&mut self, model: &mut Builder, end: [f64; 3], extrusion: f64) -> Result<()> {
        if model.segments.len() >= model.max_segments
            || end
                .iter()
                .any(|v| !v.is_finite() || v.abs() > MAX_COORDINATE)
            || !extrusion.is_finite()
            || extrusion.abs() > MAX_COORDINATE
            || !self.feed.is_finite()
            || self.feed > MAX_COORDINATE
        {
            return Err("G-code geometry exceeds its bound".into());
        }
        if end == self.position {
            return Ok(());
        }
        if extrusion > 0. && !self.arc_layer {
            self.layer(model, end[2])?
        }
        model.segments.push(Segment {
            start: self.position.map(|v| v as f32),
            end: end.map(|v| v as f32),
            extrusion_mm: extrusion as f32,
            feed_mm_min: self.feed as f32,
            tool: self.tool,
        });
        self.position = end;
        if extrusion > 0. {
            self.last_extrusion = model.segments.len()
        }
        Ok(())
    }

    pub(super) fn line(&mut self, model: &mut Builder, source: &str) -> Result<()> {
        let source = command_source(source)?;
        if source.is_empty() || source == "%" {
            return Ok(());
        }
        // Display strings and vendor macros are not motion and need no numeric interpretation.
        if source.starts_with(['M', 'm']) {
            let command = source[1..].trim_start();
            let end = command
                .bytes()
                .take_while(|b| b.is_ascii_digit() || *b == b'.')
                .count();
            match super::super::number(&command[..end]).ok() {
                Some(82.) => self.relative_e = false,
                Some(83.) => self.relative_e = true,
                _ => {}
            }
            return Ok(());
        }
        if !source.as_bytes().first().is_some_and(|b| {
            matches!(
                b.to_ascii_uppercase(),
                b'G' | b'M' | b'N' | b'T' | b'X' | b'Y' | b'Z' | b'E' | b'F'
            )
        }) {
            return Ok(());
        }
        let arguments = source[1..].trim_start();
        let command = source.split_whitespace().next().unwrap_or("");
        if command.contains('_')
            && arguments
                .as_bytes()
                .first()
                .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
            && command
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return Ok(());
        }
        if source.starts_with(['G', 'g']) {
            let end = arguments
                .bytes()
                .take_while(|b| b.is_ascii_digit() || *b == b'.')
                .count();
            if let Ok(g) = super::super::number(&arguments[..end])
                && !matches!(
                    g,
                    0. | 1. | 2. | 3. | 17. | 18. | 19. | 20. | 21. | 90. | 91. | 90.1 | 91.1 | 92.
                )
            {
                return Ok(());
            }
        }
        let w = words(source)?;
        if let Some(&tool) = w.get(&b'T') {
            if tool < 0. || tool.fract() != 0. || tool >= MAX_TOOLS {
                return Err("invalid G-code tool".into());
            }
            self.tool = tool as u16;
        }
        if w.get(&b'M') == Some(&82.) {
            self.relative_e = false;
            return Ok(());
        }
        if w.get(&b'M') == Some(&83.) {
            self.relative_e = true;
            return Ok(());
        }
        if let Some(&g) = w.get(&b'G') {
            match g {
                0. | 1. | 2. | 3. => self.motion = Some(g as u32),
                17. => {
                    self.plane = [0, 1, 2];
                    return Ok(());
                }
                18. => {
                    self.plane = [2, 0, 1];
                    return Ok(());
                }
                19. => {
                    self.plane = [1, 2, 0];
                    return Ok(());
                }
                20. => {
                    self.unit = 25.4;
                    return Ok(());
                }
                21. => {
                    self.unit = 1.;
                    return Ok(());
                }
                90. => {
                    self.relative = false;
                    self.relative_e = false;
                    return Ok(());
                }
                91. => {
                    self.relative = true;
                    self.relative_e = true;
                    return Ok(());
                }
                90.1 => {
                    self.arc_absolute = true;
                    return Ok(());
                }
                91.1 => {
                    self.arc_absolute = false;
                    return Ok(());
                }
                92. => {
                    for (axis, key) in b"XYZ".iter().enumerate() {
                        if let Some(v) = w.get(key) {
                            self.offset[axis] = self.position[axis] - v * self.unit
                        }
                    }
                    if let Some(v) = w.get(&b'E') {
                        self.extruders.insert(self.tool, v * self.unit);
                    }
                    return Ok(());
                }
                _ => return Ok(()),
            }
        }
        if let Some(&feed) = w.get(&b'F') {
            if feed <= 0. {
                return Err("invalid G-code feed".into());
            }
            self.feed = feed * self.unit
        }
        if !w.contains_key(&b'G') && !b"XYZEIJKR".iter().any(|key| w.contains_key(key)) {
            return Ok(());
        }
        let Some(motion) = self.motion else {
            return Ok(());
        };
        let mut end = self.position;
        for (axis, key) in b"XYZ".iter().enumerate() {
            if let Some(v) = w.get(key) {
                end[axis] = v * self.unit
                    + if self.relative {
                        self.position[axis]
                    } else {
                        self.offset[axis]
                    }
            }
        }
        let mut extrusion = 0.;
        if let Some(v) = w.get(&b'E') {
            let old = self.extruders.entry(self.tool).or_default();
            let next = v * self.unit + if self.relative_e { *old } else { 0. };
            extrusion = next - *old;
            *old = next;
        }
        if matches!(motion, 2 | 3) {
            self.arc(model, end, extrusion, &w, motion == 2)
        } else {
            self.segment(model, end, extrusion)
        }
    }
}
