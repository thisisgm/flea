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
    // Tab cycles the card, the optional name bar's Close button, and the volume slider.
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
            "focusNext" | "focusPrevious" if self.name_bar.is_shown() => {
                let back = action == "focusPrevious";
                self.focused = match (self.focused, back) {
                    (None, false) => Some(Hit::Close),
                    (Some(Hit::Close), false) => Some(Hit::Volume),
                    (None, true) => Some(Hit::Volume),
                    (Some(Hit::Volume), true) => Some(Hit::Close),
                    _ => None,
                };
                if focused || self.focused == Some(Hit::Volume) {
                    self.reveal_strip(cx);
                } else {
                    cx.notify();
                }
            }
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

#[cfg(test)]
#[gpui::test]
fn quick_look_volume_keys_hold_the_strip_until_focus_leaves(cx: &mut gpui::TestAppContext) {
    use crate::g2::{
        media_preview::{player, sandbox::Sandbox},
        quick_look_overlay::{doc::Doc, Body, Subject},
    };
    use flea::ui_logic_preview_core::{kinds::State, rect::Shape};
    use gpui::AppContext as _;
    use std::sync::Arc;

    let (look, media) = cx.update(|cx| {
        MediaSound::install(50, None, cx);
        let path = "/work/sample.wav";
        let player = cx.new(|cx| {
            let backend = Rc::new(Sandbox::current().unwrap());
            let mut player = player::MediaPlayer::new(backend, None, cx);
            player.subject = Some(player::Subject {
                path: path.into(),
                video: false,
                box_w: 480,
                box_h: 320,
                autoplay: false,
            });
            player
        });
        let media = Media {
            poster: None,
            player,
            known: Default::default(),
            caches: Default::default(),
            typeface: crate::list::Typeface::omarchy_default(),
            video: false,
        };
        let doc = Doc {
            view: View::Media(media.clone()),
            path: path.into(),
            page: 0,
        };
        let look = cx.new(|cx| {
            let mut look = QuickLook::new(Arc::new(crate::test_catalogs::english()));
            look.open(
                Subject {
                    hidden: false,
                    name: "sample.wav".into(),
                    icon: "audio-x-generic".into(),
                    mode: 0o100644,
                    state: State::Audio,
                    shape: Shape::unknown(State::Audio),
                    body: Body::Doc(doc),
                },
                true,
                cx,
            );
            look
        });
        (look, media)
    });
    look.update(cx, |look, cx| {
        look.action("seekForward", cx);
        look.action("cursorDown", cx);
        assert_eq!(MediaSound::get(cx).stored, 50);
        look.action("focusNext", cx);
        look.sync_volume_control(&media, cx);
        assert_eq!(look.focused, Some(Hit::Volume));
        assert!(media.caches.strip.borrow().volume.as_ref().unwrap().focused);
        assert!(look.strip_shown);
        for (action, expected) in [
            ("seekForward", 55),
            ("cursorUp", 60),
            ("seekBack", 55),
            ("cursorDown", 50),
        ] {
            look.action(action, cx);
            assert_eq!(MediaSound::get(cx).stored, expected, "{action}");
        }
    });
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(4));
    cx.run_until_parked();
    look.update(cx, |look, cx| {
        assert!(look.strip_hide_task.is_none(), "the hide timer ran");
        assert!(look.strip_shown, "the focused slider holds the strip");
        look.action("focusPrevious", cx);
        look.sync_volume_control(&media, cx);
        assert_eq!(look.focused, None);
        assert!(!media.caches.strip.borrow().volume.as_ref().unwrap().focused);
        look.action("cursorUp", cx);
        assert_eq!(MediaSound::get(cx).stored, 50);
    });
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(4));
    cx.run_until_parked();
    look.read_with(cx, |look, _| assert!(!look.strip_shown));
}
