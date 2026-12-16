//! Passive pixel measurements of the active code viewport, using only already prepared lines.
use super::{paint::Frame, CodeView};
use gpui::Hsla;
use std::rc::Rc;

#[derive(Default)]
pub(super) struct SyntaxFrame {
    pub frame: Option<Rc<Frame>>,
    pub inks: [Hsla; 7],
    /// Entries stay ascending so language_capture can binary-search them.
    pub failed: Vec<(usize, usize)>,
}

impl SyntaxFrame {
    pub(super) fn clear(&mut self) {
        self.frame = None;
        self.failed.clear();
    }
}

impl CodeView {
    pub(crate) fn language_capture(&self) -> flea::jsondoc::Json {
        use flea::jsondoc::Json;
        let paint = self.painted_syntax.borrow();
        let mut bodies = Vec::new();
        let mut colors = Vec::new();
        if let Some(frame) = &paint.frame {
            for (row_index, (_, shaped, prepared)) in frame.rows.iter().enumerate() {
                let Some(row) = shaped
                    .row
                    .checked_sub(prepared.row_offset)
                    .and_then(|row| prepared.rows.get(row))
                else {
                    continue;
                };
                for (piece_index, piece) in shaped.pieces.iter().enumerate() {
                    if paint
                        .failed
                        .binary_search(&(row_index, piece_index))
                        .is_ok()
                    {
                        continue;
                    }
                    let color = Json::Str(crate::ipc::rows::colour(paint.inks[piece.ink]));
                    if !colors.contains(&color) {
                        colors.push(color);
                    }
                    let start = row.start + piece.text_start;
                    if let Some(text) = prepared.text.get(start..start + piece.len) {
                        bodies.push(Json::Str(text.into()));
                    }
                }
            }
        }
        crate::visual::object([
            ("path", Json::Str(self.lines.path.clone())),
            (
                "answer",
                Json::Str(format!("{:?}", self.lines.answer).to_lowercase()),
            ),
            ("firstScreen", Json::Bool(self.first_screen())),
            ("total", Json::Num(self.lines.total.to_string())),
            ("bodies", Json::Arr(bodies)),
            ("colors", Json::Arr(colors)),
            (
                "inks",
                Json::Arr(
                    self.palette
                        .inks
                        .iter()
                        .map(|ink| Json::Str(crate::ipc::rows::colour(*ink)))
                        .collect(),
                ),
            ),
        ])
    }

    pub(crate) fn viewport_metrics(&self) -> (f32, f32, f32) {
        let row = self.metrics.row.max(1.);
        let (mut before, mut total) = (self.top, self.lines.shown());
        if self.wrap {
            // Unheld lines occupy one row, as rows_of() does, without scanning or preparing them.
            for (line, prepared) in self.prepared.borrow().1.iter() {
                let extra = prepared.total_rows.saturating_sub(1);
                if *line < self.lines.shown() {
                    total += extra;
                    if *line < self.top {
                        before += extra;
                    }
                }
            }
        }
        (
            before as f32 * row + self.offset,
            self.frame.1,
            total as f32 * row,
        )
    }
}
