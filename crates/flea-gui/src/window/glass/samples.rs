//! Paint samples gathered into fixed slots during glass inspection.
use super::{producers::Producer, Reader, Windows};
use crate::ipc::{server::Answer, Adapter};
use crate::palette::Theme;
use flea::ipc::wire::Reply;
use gpui::{App, Hsla, Window};
use std::sync::mpsc::SyncSender;

#[derive(Clone, Copy)]
pub(super) struct Sample {
    theme: Theme,
    alpha: u8,
}

pub(super) const OWNER_COUNT: usize = Producer::ALL.len();
pub(super) type Samples = [Option<Sample>; OWNER_COUNT];

pub(super) fn active(window: &Window, cx: &App) -> bool {
    cx.try_global::<Windows>().is_some_and(|book| {
        book.0
            .borrow()
            .get(&window.window_handle().window_id())
            .is_some_and(|mounted| mounted.inspect)
    })
}

pub(super) fn record(owner: Producer, color: Hsla, window: &Window, cx: &App) {
    let Some(draw) = window.current_draw_id() else {
        return;
    };
    let Some(book) = cx.try_global::<Windows>() else {
        return;
    };
    let mut mounted = book.0.borrow_mut();
    let Some(mounted) = mounted.get_mut(&window.window_handle().window_id()) else {
        return;
    };
    if !mounted.inspect {
        return;
    }
    if mounted.sample_draw != Some(draw) {
        mounted.samples = [None; OWNER_COUNT];
        mounted.sample_draw = Some(draw);
    }
    let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
    let alpha = (color.a * 255.).round() as u8;
    let slot = &mut mounted.samples[owner as usize];
    *slot = Some(Sample {
        theme,
        alpha: slot.map_or(alpha, |old| old.alpha.max(alpha)),
    });
}

pub(super) fn observed(window: &Window, cx: &App) -> ([Option<u8>; OWNER_COUNT], bool) {
    let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
    let mut painted = [None; OWNER_COUNT];
    let mut fresh = true;
    if let Some(book) = cx.try_global::<Windows>() {
        if let Some(mounted) = book.0.borrow().get(&window.window_handle().window_id()) {
            for (alpha, sample) in painted.iter_mut().zip(mounted.samples) {
                if let Some(sample) = sample {
                    fresh &= sample.theme == theme;
                    *alpha = Some(sample.alpha);
                }
            }
        }
    }
    let ready = fresh
        && [
            Producer::Chrome,
            Producer::Status,
            Producer::Listing,
            Producer::Body,
        ]
        .iter()
        .all(|&owner| painted[owner as usize].is_some());
    (painted, ready)
}

fn set_inspection(window: &Window, cx: &App, inspect: bool) {
    if let Some(book) = cx.try_global::<Windows>() {
        if let Some(mounted) = book
            .0
            .borrow_mut()
            .get_mut(&window.window_handle().window_id())
        {
            mounted.inspect = inspect;
            if inspect {
                mounted.samples = [None; OWNER_COUNT];
            }
        }
    }
}

pub(in crate::window) fn capture(window: &mut Window, cx: &mut App) {
    set_inspection(window, cx, true);
    // Refresh bypasses cached scene replay, so even a cached child contributes to this inspection.
    window.refresh();
    window.draw(cx).clear(cx);
    set_inspection(window, cx, false);
}

pub(in crate::window) fn inspect_call(
    window: &Window,
    cx: &mut App,
    request: &flea::ipc::wire::Request,
    answer: &std::sync::mpsc::SyncSender<crate::ipc::server::Answer>,
) -> bool {
    use flea::ipc::{registry, wire::Request};
    let (target, function, arguments) = match request {
        Request::Call {
            target,
            function,
            arguments,
        } if target == "flea" && function == "glass" => (target, function, arguments),
        _ => return false,
    };
    if let Err(reply) = registry::validate(target, function, arguments) {
        let _ = answer.try_send(Answer { reply, quit: false });
        return true;
    }
    let mounted = cx.try_global::<Windows>().is_some_and(|book| {
        book.0
            .borrow()
            .contains_key(&window.window_handle().window_id())
    });
    if !mounted {
        if let Some(reply) = (Reader { window, cx }).call("glass", &[]) {
            let _ = answer.try_send(Answer { reply, quit: false });
        }
        return true;
    }
    let answer = DeferredAnswer(Some(answer.clone()));
    window.defer(cx, move |window, cx| {
        capture(window, cx);
        if let Some(reply) = (Reader { window, cx }).call("glass", &[]) {
            answer.send(reply);
        }
    });
    true
}

struct DeferredAnswer(Option<SyncSender<Answer>>);

impl DeferredAnswer {
    fn send(mut self, reply: Reply) {
        if let Some(answer) = self.0.take() {
            let _ = answer.try_send(Answer { reply, quit: false });
        }
    }
}

impl Drop for DeferredAnswer {
    fn drop(&mut self) {
        if let Some(answer) = self.0.take() {
            let reply = Reply::error(3, "FLEA_IPC_UNAVAILABLE flea.glass: window closed");
            let _ = answer.try_send(Answer { reply, quit: false });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_inspection_dropped_before_the_window_draws_answers_unavailable() {
        let (send, receive) = std::sync::mpsc::sync_channel(1);
        drop(DeferredAnswer(Some(send)));
        let answer = receive.try_recv().unwrap();
        assert_eq!(
            answer.reply,
            Reply::error(3, "FLEA_IPC_UNAVAILABLE flea.glass: window closed")
        );
        assert!(!answer.quit);
    }
}
