//! What a backend event asks of the window: nothing, its open sheet's sources, or a frame.
use crate::state::Shell;
use gpui::{Context, Window};

/// Ordered, so a batch asks for the most any of its events asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Effect {
    /// Stored for a hidden view: nothing to draw and no source of an open sheet changed.
    Silent,
    /// No new frame, but an open sheet reads its sources again.
    Sheet,
    Frame,
}

impl From<bool> for Effect {
    fn from(drawn: bool) -> Self {
        if drawn {
            Self::Frame
        } else {
            Self::Sheet
        }
    }
}

impl Shell {
    pub(super) fn settle_effect(
        &mut self,
        side: usize,
        effect: Effect,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if effect == Effect::Silent {
            return;
        }
        if self.settings.sheet.is_some() && side == self.focus_side {
            self.sync_palette_menu(window, cx);
            self.refresh_sheet_sources(cx);
        } else if side != self.focus_side {
            self.refresh_job_palette(cx);
        }
        if effect == Effect::Frame {
            cx.notify();
        }
    }
}
