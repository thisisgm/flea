//! The clipboard family uses the pane backend's existing ordered pipe.
use super::seams::Wire;
use crate::backend::Backend;
use crate::pane::requests::RowAction;

// The pane backend's ordered pipe; a stopped backend takes nothing.
pub(crate) struct PaneWire<'a>(pub(crate) Option<&'a Backend>);

impl Wire for PaneWire<'_> {
    fn send(&self, line: String) -> bool {
        self.0.is_some_and(|backend| backend.line(line).is_ok())
    }

    fn paths(&self, listing: u64, rows: Vec<usize>) -> bool {
        let Ok(listing) = usize::try_from(listing) else {
            return false;
        };
        self.0
            .is_some_and(|backend| backend.rows("paths", RowAction { listing, rows }).is_ok())
    }
}
