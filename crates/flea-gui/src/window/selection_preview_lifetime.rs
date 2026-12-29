//! Retired frames and cancellation live with the retained selection owner.
use super::docs::Doc;
use super::*;
use gpui::{ImageAssetLoader, Window};

#[cfg(test)]
#[path = "selection_preview_retention_tests.rs"]
mod retention_tests;

impl SelectionPreview {
    pub(super) fn pause(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.refinement_mode == super::owner::RefinementMode::Covered {
            return;
        }
        self.refinement_mode = super::owner::RefinementMode::Covered;
        self.timer = None;
        self.cancel_pending(window, cx);
        self.port.cancel();
        self.stop_media(window, cx);
        self.suspend_drawn_font(cx);
        if let Some(frame) = &mut self.drawn {
            frame.quality.clear(cx);
        }
    }

    pub(super) fn hold_navigation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.refinement_mode != RefinementMode::Navigating {
            self.refinement_mode = RefinementMode::Navigating;
            self.hold_follow(None, window, cx);
            self.stop_media(window, cx);
            self.suspend_drawn_font(cx);
            self.gif = None;
        }
        self.reveal(cx);
    }

    pub(super) fn stop_media(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(frame) = self.drawn.as_mut() else {
            return;
        };
        let Mounted::Media(player) = &mut frame.mounted else {
            return;
        };
        let Some(player) = player.take() else {
            return;
        };
        if let Some(image) = player.read(cx).frame.clone()
            && let Some(poster) = frame.image.replace(image)
        {
            window.defer(cx, move |window, cx| cx.drop_image(poster, Some(window)));
        }
        player.update(cx, |player, cx| player.close(cx));
    }
    pub(crate) fn dispose(&mut self, frame: Frame, window: &mut Window, cx: &mut Context<Self>) {
        self.dispose_with(frame, true, window, cx);
    }

    pub(crate) fn dispose_with(
        &mut self,
        mut frame: Frame,
        release_code: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        frame.quality.clear(cx);
        match &mut frame.mounted {
            Mounted::Pdf(pdf) => pdf.update(cx, |pdf, cx| pdf.close(cx)),
            Mounted::Model(model) => model.update(cx, |model, cx| model.hide(cx)),
            Mounted::Media(player) => {
                if let Some(player) = player.take() {
                    player.update(cx, |player, cx| player.close(cx));
                }
            }
            Mounted::Doc(doc) => close_doc(doc, release_code, window, cx),
            Mounted::Basic => {}
        }
        if let Some(source) = frame.source.take() {
            cx.remove_asset::<ImageAssetLoader>(&source);
        }
        if let Some(source) = frame.animation_source.take() {
            cx.remove_asset::<ImageAssetLoader>(&source);
        }
        // A window's deferred callback runs with that window lent out of App, so name it or the drop misses it.
        if let Some(image) = frame.image.take() {
            window.defer(cx, move |window, cx| cx.drop_image(image, Some(window)));
        }
        if let Some(image) = frame.animation.take() {
            window.defer(cx, move |window, cx| cx.drop_image(image, Some(window)));
        }
        frame.thumb_observation = None;
        self.retired.push(frame);
        let entity = cx.entity().downgrade();
        window.defer(cx, move |_, cx| {
            let _ = entity.update(cx, |view, _| view.retired.clear());
        });
    }
    pub(super) fn cancel_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(frame) = self.pending.take() {
            if frame.kind != Kind::Font {
                self.outbox.borrow_mut().push(format!(
                    r#"{{"c":"thumbcancel","rows":[{}]}}"#,
                    frame.subject.index
                ));
                self.outbox.borrow_mut().push(format!(
                    r#"{{"c":"code","slot":"column","token":{},"text":"","count":1}}"#,
                    token()
                ));
            }
            self.dispose_with(frame, false, window, cx);
        }
    }
    pub(crate) fn hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_content(window, cx);
        self.stop_observing_frames();
        // The ask goes with the watch, so a frame shown again later asks afresh.
        self.previewer = (None, 0, None);
        if self.class.as_ref().is_some_and(|(_, class)| class == "?") {
            self.class = None;
        }
        self.visible = false;
        self.refinement_mode = RefinementMode::Active;
        self.picture_resize = Default::default();
        *self.rect.borrow_mut() = None;
    }

    pub(super) fn clear_content(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.loading_mark.show(false, Default::default());
        self.cancel_pending(window, cx);
        if let Some(frame) = self.drawn.take() {
            self.dispose(frame, window, cx);
        }
        self.timer = None;
        self.gif = None;
        observation::release(&mut self.port.0.borrow_mut(), self.now(cx), "hidden", false);
        self.port.cancel();
        self.port.0.borrow_mut().ready = false;
        *self.frame_rect.borrow_mut() = None;
        *self.play_rect.borrow_mut() = None;
    }
    pub(super) fn arm(&mut self, due: Option<u64>, cx: &mut Context<Self>) {
        let Some(due) = due else {
            self.timer = None;
            return;
        };
        if self.timer.as_ref().is_some_and(|(at, _)| *at == due) {
            return;
        }
        let wait = due.saturating_sub(self.now(cx));
        self.timer = Some((
            due,
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(wait))
                    .await;
                let _ = this.update(cx, |view, cx| {
                    view.timer = None;
                    cx.notify();
                });
            }),
        ));
    }
}

pub(super) fn frame_uses_code(frame: &Frame) -> bool {
    matches!(
        &frame.mounted,
        Mounted::Doc(
            Doc::Code(_) | Doc::Markdown(_) | Doc::Html(_) | Doc::Table(_) | Doc::Office(_)
        )
    )
}

fn close_doc(doc: &Doc, release_code: bool, window: &mut Window, cx: &mut gpui::App) {
    if !release_code {
        match doc {
            Doc::Code(view) => {
                view.update(cx, |view, cx| view.close_replaced(cx));
                return;
            }
            Doc::Html(view) => {
                if let Some(code) = view.read(cx).source.clone() {
                    code.update(cx, |code, cx| code.close_replaced(cx));
                }
            }
            _ => {}
        }
    }
    doc.close(window, cx);
}
