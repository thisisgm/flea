pub(super) const MAX_WIDTH: i32 = 8192;
pub(super) const MAX_HEIGHT: i32 = 1400;
pub(super) const MAX_AREA: usize = 2 * 1024 * 1024;

#[derive(Debug)]
pub(super) enum DrawError {
    Invalid,
    TooLarge,
}

#[derive(Clone, Copy)]
pub(super) struct Rect {
    pub(super) left: i32,
    pub(super) bottom: i32,
    pub(super) right: i32,
    pub(super) top: i32,
}

impl Rect {
    pub(super) fn from_edges(
        left: f32,
        bottom: f32,
        right: f32,
        top: f32,
    ) -> Result<Self, DrawError> {
        if ![left, bottom, right, top].into_iter().all(f32::is_finite) {
            return Err(DrawError::Invalid);
        }
        if left.abs().max(right.abs()) > MAX_WIDTH as f32
            || bottom.abs().max(top.abs()) > MAX_HEIGHT as f32
        {
            return Err(DrawError::TooLarge);
        }
        Ok(Self {
            left: left.floor() as i32,
            bottom: bottom.floor() as i32,
            right: right.ceil() as i32,
            top: top.ceil() as i32,
        })
    }

    pub(super) fn include(&mut self, other: Self) {
        self.left = self.left.min(other.left);
        self.bottom = self.bottom.min(other.bottom);
        self.right = self.right.max(other.right);
        self.top = self.top.max(other.top);
    }

    /// Scale the logical box and add one transparent device pixel per edge.
    pub(super) fn raster(self, scale: f32) -> Self {
        let device = |edge| (edge as f32 * scale).round() as i32;
        let left = device(self.left) - 1;
        let top = device(self.top) + 1;
        Self {
            left,
            top,
            right: left + device(self.right - self.left) + 2,
            bottom: top - device(self.top - self.bottom) - 2,
        }
    }

    pub(super) fn size(self, area_limit: usize) -> Result<[u32; 2], DrawError> {
        let width = self.right - self.left;
        let height = self.top - self.bottom;
        if width <= 0 || height <= 0 {
            return Err(DrawError::Invalid);
        }
        if width > MAX_WIDTH
            || height > MAX_HEIGHT
            || width as usize * height as usize > area_limit.min(MAX_AREA)
        {
            return Err(DrawError::TooLarge);
        }
        Ok([width as u32, height as u32])
    }
}
