//! Action wheel state, dynamic format sub-entries, keyboard/pointer navigation, and path cache.
use super::geometry::{self, CLOSED_SCALE};
use crate::reveal::{Frame, Reveal};
use flea::ui_logic_print_convert::wheel;
use gpui::{Path, Pixels};
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Actions,
    Convert,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WheelItem {
    pub id: &'static str,
    pub format: Option<&'static str>,
    pub label: String,
    pub glyph: &'static str,
    pub sub_convert: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WheelChoice {
    Copy,
    MoveTo,
    CopyPath,
    Shelf,
    CompressZip,
    Terminal,
    Convert { path: String, format: &'static str },
}

#[derive(Clone, Debug, Default)]
pub struct WheelCapture {
    pub side: usize,
    pub id: u64,
    pub listing: usize,
    pub rows: Vec<usize>,
    pub cursor: usize,
    pub path: String,
    pub identity: String,
    pub held_paths: Vec<String>,
    pub snapshot_paths: Option<Vec<String>>,
    pub ready: bool,
    pub failed: bool,
}

#[derive(Clone, Debug)]
pub struct PendingWheelChoice {
    pub capture_id: u64,
    pub choice: WheelChoice,
    pub validating: bool,
}

#[derive(Clone, Debug)]
pub struct Target {
    pub side: usize,
    pub path: Option<String>,
    pub ext: Option<String>,
    pub capture: WheelCapture,
}

struct CachedPaths {
    count: usize,
    cx_bits: u32,
    cy_bits: u32,
    scale_bits: u32,
    paths: Vec<(Path<Pixels>, Path<Pixels>)>,
}

pub struct ActionWheel {
    pub opened: bool,
    pub mode: Option<Mode>,
    pub highlighted: Option<usize>,
    pub center: (f32, f32),
    pub requested_at: Option<(f32, f32)>,
    pub ui_scale: f32,
    pub side: usize,
    pub target_path: Option<String>,
    pub target_ext: Option<String>,
    pub capture: Option<WheelCapture>,
    pub pending: Option<PendingWheelChoice>,
    pub items: Vec<WheelItem>,
    reveal: Reveal,
    pub(crate) frame: Frame,
    cache: Option<CachedPaths>,
}

impl Default for ActionWheel {
    fn default() -> Self {
        Self {
            opened: false,
            mode: None,
            highlighted: None,
            center: (0.0, 0.0),
            requested_at: None,
            ui_scale: 1.0,
            side: 0,
            target_path: None,
            target_ext: None,
            capture: None,
            pending: None,
            items: Vec::new(),
            reveal: Reveal::default(),
            frame: Frame::default(),
            cache: None,
        }
    }
}

impl ActionWheel {
    pub fn visible(&self) -> bool {
        self.opened || self.reveal.visible()
    }

    pub fn is_dense(&self) -> bool {
        self.items.len() > 6
    }

    pub fn open_at(
        &mut self,
        target: Target,
        at: Option<(f32, f32)>,
        viewport: (f32, f32),
        initial: Mode,
    ) {
        self.side = target.side;
        self.target_path = target.path;
        self.target_ext = target.ext;
        self.capture = Some(target.capture);
        self.pending = None;
        self.requested_at = at;
        self.center = geometry::clamp_center_scaled(at, viewport.0, viewport.1, self.ui_scale);
        self.highlighted = None;
        self.mode = Some(initial);
        self.opened = true;
        self.rebuild_items();
    }

    /// Incorporates resolved paths from the backend snapshot (including off-window single targets).
    pub fn apply_snapshot(&mut self, names: Option<Vec<String>>, single_regular_file: bool) {
        let Some(capture) = self.capture.as_mut() else {
            return;
        };
        capture.ready = true;
        let first_path = names.as_ref().and_then(|list| list.first().cloned());
        capture.snapshot_paths = names;
        if single_regular_file && capture.rows.len() == 1 && self.target_path.is_none() {
            if let Some(path) = first_path {
                let ext = wheel::extension_of(&path);
                self.target_path = Some(path);
                self.target_ext = (!ext.is_empty()).then_some(ext);
                self.rebuild_items();
            }
        }
    }

    pub fn sync_viewport(&mut self, viewport: (f32, f32)) {
        self.sync_layout(viewport, self.ui_scale);
    }

    pub fn sync_layout(&mut self, viewport: (f32, f32), ui_scale: f32) {
        let clamped = ui_scale.clamp(0.85, 2.0);
        if (self.ui_scale - clamped).abs() > 1e-4 {
            self.ui_scale = clamped;
            self.cache = None;
        }
        if self.opened {
            self.center = geometry::clamp_center_scaled(
                self.requested_at,
                viewport.0,
                viewport.1,
                self.ui_scale,
            );
        }
    }

    pub fn close(&mut self) -> bool {
        if !self.opened {
            return false;
        }
        self.opened = false;
        self.highlighted = None;
        true
    }

    pub(crate) fn sample_animation(&mut self, now: Instant, reduced_motion: bool) -> Frame {
        let frame = self.reveal.sample(self.opened, now, reduced_motion);
        self.frame = frame;
        if !frame.visible && !self.opened {
            self.mode = None;
            self.items.clear();
            self.cache = None;
        }
        frame
    }

    pub fn current_scale(&self) -> f32 {
        CLOSED_SCALE + (1.0 - CLOSED_SCALE) * self.frame.opacity
    }

    pub fn sector_paths(&mut self, stroke_width: f32) -> &[(Path<Pixels>, Path<Pixels>)] {
        let count = self.items.len();
        let scale = self.current_scale() * self.ui_scale;
        let (cx, cy) = self.center;
        let hit = self.cache.as_ref().is_some_and(|c| {
            c.count == count
                && c.cx_bits == cx.to_bits()
                && c.cy_bits == cy.to_bits()
                && c.scale_bits == scale.to_bits()
        });
        if !hit {
            self.cache = Some(CachedPaths {
                count,
                cx_bits: cx.to_bits(),
                cy_bits: cy.to_bits(),
                scale_bits: scale.to_bits(),
                paths: geometry::build_sector_paths(count, cx, cy, scale, stroke_width),
            });
        }
        &self.cache.as_ref().expect("populated").paths
    }

    pub fn set_mode(&mut self, mode: Mode) {
        if self.mode != Some(mode) {
            self.mode = Some(mode);
            self.highlighted = None;
            self.rebuild_items();
        }
    }

    pub fn toggle_convert(&mut self) {
        let can_convert = self
            .target_ext
            .as_deref()
            .is_some_and(|e| !wheel::conversion_formats(e).is_empty());
        let next = match self.mode {
            Some(Mode::Convert) => Mode::Actions,
            _ if can_convert => Mode::Convert,
            _ => return,
        };
        self.set_mode(next);
    }

    pub fn step(&mut self, delta: isize) {
        let count = self.items.len();
        if count == 0 {
            return;
        }
        self.highlighted = Some(match self.highlighted {
            None => {
                if delta > 0 {
                    0
                } else {
                    count - 1
                }
            }
            Some(cur) => (cur as isize + delta).rem_euclid(count as isize) as usize,
        });
    }

    pub fn pointer_at(&mut self, x: f32, y: f32) {
        self.highlighted = geometry::index_at_scaled(
            x - self.center.0,
            y - self.center.1,
            self.items.len(),
            self.ui_scale,
        );
    }

    pub fn choose(&mut self, index: usize) -> Option<WheelChoice> {
        let item = self.items.get(index)?.clone();
        if item.sub_convert {
            self.set_mode(Mode::Convert);
            return None;
        }
        let choice = if let Some(format) = item.format {
            let path = self.target_path.clone()?;
            WheelChoice::Convert { path, format }
        } else {
            match item.id {
                "copy" => WheelChoice::Copy,
                "move" => WheelChoice::MoveTo,
                "path" => WheelChoice::CopyPath,
                "shelf" => WheelChoice::Shelf,
                "compress" => WheelChoice::CompressZip,
                "terminal" => WheelChoice::Terminal,
                _ => return None,
            }
        };
        self.close();
        Some(choice)
    }

    pub fn center_text(&self) -> String {
        if let Some(item) = self.highlighted.and_then(|i| self.items.get(i)) {
            return item.label.clone();
        }
        match self.mode {
            Some(Mode::Convert) => "Convert".into(),
            _ => "Actions".into(),
        }
    }

    pub fn center_sub_text(&self) -> String {
        if let Some(item) = self.highlighted.and_then(|i| self.items.get(i)) {
            return if self.mode == Some(Mode::Convert) {
                "Enter to convert".into()
            } else if item.sub_convert {
                "Enter for options".into()
            } else {
                "Enter to run".into()
            };
        }
        match self.mode {
            Some(Mode::Convert) => "Esc to go back".into(),
            _ => format!("{} file actions", self.items.len()),
        }
    }

    fn rebuild_items(&mut self) {
        self.cache = None;
        self.items.clear();
        if self.mode == Some(Mode::Convert) {
            let Some(ext) = self.target_ext.as_deref() else {
                return;
            };
            for fmt in wheel::conversion_formats(ext) {
                self.items.push(WheelItem {
                    id: "convert:format",
                    format: Some(fmt),
                    label: wheel::format_label(fmt),
                    glyph: wheel::format_glyph(fmt),
                    sub_convert: false,
                });
            }
            return;
        }
        let can_convert = self
            .target_ext
            .as_deref()
            .is_some_and(|ext| !wheel::conversion_formats(ext).is_empty());
        let root = [
            ("copy", "Copy", "copy", false),
            ("move", "Move to", "move-horizontal", false),
            ("path", "Copy path", "file-text", false),
            ("shelf", "Shelf", "shelf", false),
            ("compress", "Compress", "archive", false),
            ("convert", "Convert", "sliders", true),
            ("terminal", "Terminal", "terminal", false),
        ];
        for (id, label, glyph, sub_convert) in root {
            if sub_convert && !can_convert {
                continue;
            }
            self.items.push(WheelItem {
                id,
                format: None,
                label: label.into(),
                glyph,
                sub_convert,
            });
        }
    }
}
