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

use flea::ui_logic_send_share::dialogue::{Dialogue, Phase};
use gpui::{ScrollHandle, Task};

/// The one card over the panes, with the timer that keeps its device list fresh.
#[derive(Default)]
pub(crate) struct Card {
    pub model: Dialogue,
    /// Dropping the wake stops looking; closing the card therefore also stops discovery.
    pub cycle: Option<Task<()>>,
    /// The bounded device body's scroll state; rows are revealed only by keyboard/selection changes.
    pub scroll: ScrollHandle,
}

impl Card {
    pub fn showing(&self) -> bool {
        self.model.opened
    }

    pub fn shut(&mut self) {
        self.cycle = None;
        self.scroll = ScrollHandle::new();
        self.model = Dialogue::default();
    }

    /// Reveal the selected device on the next layout. The caption is child zero of the tracked body.
    pub fn reveal_cursor(&self) {
        if self.model.devices.is_empty()
            || matches!(self.model.phase, Phase::Sending | Phase::Failed)
        {
            return;
        }
        if self.model.cursor == 0 {
            self.scroll.set_offset(gpui::Point::default());
        }
        self.scroll.scroll_to_item(self.model.cursor + 1);
    }
}
