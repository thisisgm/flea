//! Turns video decoding off when frames arrive without paints, and restores it on the next draw.
use super::MediaPlayer;
use crate::g2::media_preview::view::Shown;
use flea::ui_logic_media_preview::{frame::Command, player::Playback};
use gpui::Context;

/// Consecutive decoded frames without a paint before turning the picture off (1.5 s at 30 fps).
pub const UNPAINTED_LIMIT: u32 = 45;

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct PictureGate {
    off: bool,
    last_paint: u64,
    unpainted: u32,
}

impl PictureGate {
    pub(super) fn reset(&mut self, painted: &Shown) {
        *self = Self {
            last_paint: painted.borrow().paints,
            ..Self::default()
        };
    }
}

impl MediaPlayer {
    pub fn picture_off(&self) -> bool {
        self.hide.off
    }

    pub fn show_picture(&mut self, cx: &mut Context<Self>) {
        if !self.hide.off {
            return;
        }
        self.hide.reset(&self.painted);
        self.send(Command::Picture(true));
        self.set_awake(self.state.keeps_awake(), cx);
    }

    pub(super) fn note_frame(&mut self, cx: &mut Context<Self>) {
        let paints = self.painted.borrow().paints;
        if paints != self.hide.last_paint {
            self.hide.last_paint = paints;
            self.hide.unpainted = 0;
        }
        if !self.state.has_video || self.state.playback != Playback::Playing || self.hide.off {
            return;
        }
        self.hide.unpainted += 1;
        if self.hide.unpainted >= UNPAINTED_LIMIT {
            self.hide.off = true;
            self.hide.unpainted = 0;
            self.send(Command::Picture(false));
            self.set_awake(false, cx);
            self.hide(cx);
        }
    }
}
