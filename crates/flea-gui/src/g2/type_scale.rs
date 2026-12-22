//! Overlay dimensions follow the active face. Hairlines and raster coordinates stay in pixels.
use crate::list::{Metrics, Typeface};
use gpui::{px, Pixels};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TypeScale {
    pub body: f32,
    pub caption: f32,
    pub bar: f32,
}

impl TypeScale {
    pub fn at(face: &Typeface) -> Self {
        Self {
            body: face.body.into(),
            caption: face.caption.into(),
            bar: Metrics::for_typeface(face).chrome,
        }
    }

    pub fn segments(self) -> crate::controls::SegmentMetrics {
        crate::controls::SegmentMetrics::scaled(self.body / 14.)
    }

    pub fn of(self, board: f32) -> f32 {
        (board * self.body / 14.).round()
    }

    pub fn px(self, board: f32) -> Pixels {
        px(self.of(board))
    }
}

impl Default for TypeScale {
    fn default() -> Self {
        Self::at(&Typeface::omarchy_default())
    }
}
