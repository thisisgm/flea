//! Preview.qml's media-strip lifetime: four seconds after contact, held seek and volume drags stay visible.
use super::{
    doc::{Media, View},
    Hit, QuickLook,
};
use crate::g2::media_preview::{
    sound::MediaSound,
    strip::{VolumeControl, VOLUME_STEP},
};
use gpui::Context;
use std::rc::Rc;
use std::time::Duration;

impl QuickLook {
    // Media has no bar. Tab in either direction toggles its one slider and the card.
    pub(super) fn volume_action(
        &mut self,
        media: &Media,
        action: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.revealed || media.player.read(cx).subject.is_none() {
            return false;
        }
        let focused = self.focused == Some(Hit::Volume);
        match action {
            "focusNext" | "focusPrevious" => {
                self.focused = (!focused).then_some(Hit::Volume);
                self.reveal_strip(cx);
            }
            "seekForward" | "cursorUp" if focused => self.adjust_volume(VOLUME_STEP, cx),
            "seekBack" | "cursorDown" if focused => self.adjust_volume(-VOLUME_STEP, cx),
            _ => return false,
        }
        true
    }

    fn adjust_volume(&mut self, step: i32, cx: &mut Context<Self>) {
        let kept = MediaSound::update(cx, |sound| sound.nudge(step));
        MediaSound::kept(kept, cx);
        self.reveal_strip(cx);
    }

    pub(super) fn sync_volume_control(&self, media: &Media, cx: &Context<Self>) {
        let mut cache = media.caches.strip.borrow_mut();
        if !self.revealed {
            cache.volume = None;
            return;
        }
        let generation = self.chrome_generation;
        let focused = self.focused == Some(Hit::Volume);
        if let Some(control) = cache.volume.as_mut().filter(|v| v.generation == generation) {
            control.focused = focused;
            return;
        }
        let owner = cx.entity().downgrade();
        cache.volume = Some(VolumeControl {
            generation,
            focused,
            adjust: Rc::new(move |step, cx| {
                let _ = owner.update(cx, |look, cx| {
                    if !look.revealed || look.chrome_generation != generation {
                        return;
                    }
                    let Some(doc) = look.subject().and_then(|s| s.body.doc()) else {
                        return;
                    };
                    let View::Media(media) = &doc.view else {
                        return;
                    };
                    if media.caches.strip.borrow().mute.is_some()
                        && media.player.read(cx).subject.is_some()
                    {
                        look.adjust_volume(step, cx);
                    }
                });
            }),
        });
    }

    pub(super) fn reveal_strip(&mut self, cx: &mut Context<Self>) {
        if !self.subject.as_ref().is_some_and(|subject| {
            subject
                .body
                .doc()
                .is_some_and(|doc| matches!(doc.view, View::Media(_)))
        }) {
            return;
        }
        self.strip_shown = true;
        cx.notify();
        self.strip_hide_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(4)).await;
            let _ = this.update(cx, |look, cx| {
                let held = look.subject.as_ref().is_some_and(|subject| {
                    subject.body.doc().is_some_and(|doc| match &doc.view {
                        View::Media(media) => media.caches.strip.borrow().held(),
                        _ => false,
                    })
                });
                if held {
                    look.reveal_strip(cx);
                } else {
                    look.strip_shown = look.focused == Some(Hit::Volume);
                    look.strip_hide_task = None;
                    cx.notify();
                }
            });
        }));
    }
}
