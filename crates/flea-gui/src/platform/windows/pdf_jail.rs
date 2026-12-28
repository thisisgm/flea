//! Windows PDF preview stub matching `doc_preview::pdf_jail::Document`.
use super::poppler::{ExtractedText, Failure, Raster};
use std::path::Path;

pub struct Document;

impl Document {
    pub fn open(_path: &Path) -> Result<Self, Failure> {
        Err(Failure::Unreadable)
    }
    pub fn page_count(&self) -> usize {
        0
    }
    pub fn page_size(&self, _index: usize) -> Option<(f64, f64)> {
        None
    }
    pub fn render(&self, _index: usize, _width: u32) -> Option<Raster> {
        None
    }
    pub(super) fn page_text(&self, _index: usize) -> ExtractedText {
        ExtractedText::Failed
    }
}
