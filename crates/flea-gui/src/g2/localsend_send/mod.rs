//! The LocalSend card: one centred dialogue that owns discovery, the pick and the verdict.
//!
//! The pure state lives in `flea::ui_logic_send_share::dialogue`; this module is the window host.
pub(crate) mod host;
mod host_backend;
mod host_reply;
pub(crate) mod keys;
pub(crate) mod layer;
mod layer_controls;

#[cfg(test)]
mod tests;

use flea::ui_logic_send_share::dialogue::Dialogue;
use gpui::Task;

/// The one card over the panes, with the timer that keeps its device list fresh.
#[derive(Default)]
pub(crate) struct Card {
    pub model: Dialogue,
    /// Dropping the wake stops looking; closing the card therefore also stops discovery.
    pub cycle: Option<Task<()>>,
}

impl Card {
    pub fn showing(&self) -> bool {
        self.model.opened
    }

    pub fn shut(&mut self) {
        self.cycle = None;
        self.model = Dialogue::default();
    }
}
