//! Documents in the preview: the PDF surface, rendered in the preview worker with a page cache here, for the column's stack and Quick Look.
mod cache;
pub mod markdown;
mod paging;
pub mod pdf_jail;
mod pdf_selection;
pub mod poppler;
pub mod render;
pub mod selection;
pub mod surface;
pub mod view;
// The web part: the code view, HTML, font and archive pages.
pub mod archive;
pub mod code;
pub mod font;
pub mod html;

pub use render::reap;
pub use view::{Bar, CopyHost, Metrics, Palette, PdfView};

/// Open the same regular file whose size we checked, including for non-UTF-8 paths.
/// Call only on a worker. Readers must also bound what they consume if the file grows.
fn open_bounded(path: &str, limit: u64) -> Option<std::fs::File> {
    let file = flea::backend::regfile::open_regular(&flea::bytename::view(path))?;
    (file.metadata().ok()?.len() <= limit).then(|| file.into_inner())
}

/// The views' line pitch, as a multiple of the caption size.
const LINE_PITCH: f32 = 1.4;
/// The CSV table's compact pitch, as a multiple of the caption size.
const TABLE_LINE_PITCH: f32 = 1.3;

/// The board's line box from its presentation size: 17 px for a 12 px caption, 20 px for a 14 px body.
pub fn line_pitch(caption: f32) -> f32 {
    (caption * LINE_PITCH).round()
}

/// CSV retains its compact caption line box.
pub fn table_line_pitch(caption: f32) -> f32 {
    (caption * TABLE_LINE_PITCH).round()
}

// Office documents and the CSV table view.
pub mod csv;
pub mod office;

#[cfg(test)]
mod scroll_tests;

#[cfg(test)]
mod html_capture_tests;

#[test]
fn vf4_code_pitch_follows_the_caption_token_at_each_text_size() {
    for (caption, expected) in [(10., 14.), (12., 17.), (14., 20.), (16., 22.)] {
        assert_eq!(line_pitch(caption), expected);
    }
    assert_eq!(
        table_line_pitch(12.),
        16.,
        "CSV keeps its 16 px rows at a 12 px caption"
    );
}
