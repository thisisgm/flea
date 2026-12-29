// Row actions keep the generation and indices the user saw.
use super::Held;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowAction {
    pub listing: usize,
    pub rows: Vec<usize>,
}

pub fn capture(held: &Held, busy: bool, rows: Vec<usize>) -> Option<RowAction> {
    if busy || held.listing == 0 || rows.is_empty() || rows.iter().any(|&row| row >= held.total) {
        return None;
    }
    Some(RowAction {
        listing: held.listing,
        rows,
    })
}

pub fn current(action: &RowAction, held: &Held, busy: bool) -> bool {
    !busy && action.listing > 0 && action.listing == held.listing
}

pub fn swallows(busy: bool, action: &str) -> bool {
    busy && !action.is_empty()
        && !flea::keys::actions::is_window_command(action)
        && !matches!(
            action,
            "open"
                | "parent"
                | "historyBack"
                | "historyForward"
                | "goHome"
                | "swapPanes"
                | "focusLeftPane"
                | "focusRightPane"
                | "openInOtherPane"
                | "escape"
                | "viewList"
                | "viewColumns"
                | "viewGrid"
                | "viewDual"
                | "sidebar"
                | "windowNew"
                | "togglePreview"
                | "reload"
        )
}
