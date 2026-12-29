//! Plain-data stand-ins for contracts other units own, wired at the join.

use flea::ui_logic_device_rail::RailEntry;

/// One drive row the rail draws now, at its flat rail index. A folded DEVICES section draws none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DriveRow {
    pub index: usize,
    pub device: String,
    pub path: String,
}

/// G1.11 rail host: what the unlock host reads of the rail.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RailView {
    /// Every listed drive, drawn or folded.
    pub devices: Vec<RailEntry>,
    pub rows: Vec<DriveRow>,
    pub cursor: Option<usize>,
    /// A section heading holds the cursor.
    pub heading: bool,
}
