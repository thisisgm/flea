//! What waits for Frame 1: services no first frame draws, the first viewport's pictures and the page list of this launch.
use crate::state::Shell;
use gpui::{Context, Entity, Window};
use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    sync::{Mutex, PoisonError},
    time::Duration,
};

/// X11 and headless windows get no presentation feedback, and a hidden Wayland window gets it late.
pub(crate) const SERVICES_FALLBACK: Duration = Duration::from_millis(400);
/// The page list is recorded a little later, so a slow first frame still has its pages in it.
const RECORD_FALLBACK: Duration = Duration::from_millis(500);

/// Whether this window's Frame 1 is on screen, or its fallback gave up waiting for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FirstFrame {
    Waiting,
    Presented,
}

static PREFETCH_TARGET: Mutex<Option<(PathBuf, u32)>> = Mutex::new(None);

/// Names the page list this launch records once, after Frame 1.
pub fn set_prefetch_target(list: PathBuf, shell_pid: u32) {
    *PREFETCH_TARGET
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = Some((list, shell_pid));
}

fn record_prefetch(presented: bool) {
    let target = PREFETCH_TARGET
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    if let Some((list, pid)) = target {
        let _ = std::thread::Builder::new()
            .name("flea-prefetch-record".into())
            .spawn(move || flea::prefetch::record_self_after_present(list, pid, presented));
    }
}

/// Called before any frame is drawn: Wayland holds its callbacks through draw, so a later observer misses Frame 1.
pub(super) fn arm(shell: &Entity<Shell>, window: &mut Window, cx: &mut gpui::App) {
    let waiting = shell.downgrade();
    let fallback = window.spawn(cx, async move |cx| {
        cx.background_executor().timer(SERVICES_FALLBACK).await;
        let _ = cx.update(|window, cx| {
            waiting.update(cx, |shell, cx| shell.start_after_first_frame(window, cx))
        });
        cx.background_executor()
            .timer(RECORD_FALLBACK - SERVICES_FALLBACK)
            .await;
        record_prefetch(false);
    });
    let fallback = Rc::new(RefCell::new(Some(fallback)));
    let shell = shell.downgrade();
    window
        .observe_frame_presented(cx, move |window, cx| {
            // Taken on the first presented frame, so every later one returns here.
            if fallback.borrow_mut().take().is_none() {
                return;
            }
            record_prefetch(true);
            let _ = shell.update(cx, |shell, cx| shell.start_after_first_frame(window, cx));
        })
        .detach();
}

impl Shell {
    /// Runs once per window, right after Frame 1 or when its fallback fires.
    pub(crate) fn start_after_first_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.first_frame, FirstFrame::Presented) == FirstFrame::Presented
        {
            return;
        }
        // Never sooner: the compositor reads its own files to show the window, and a cold disk serves both.
        self.warm_video_worker(cx);
        self.ask_first_pictures(cx);
        // Ahead of the rest, because a drag or a key can follow the first frame at once.
        self.follow_file_drags(window, cx);
        self.follow_user_keys(window, cx);
        if crate::g2::context_menus::keycaps::watch(cx).is_some() {
            cx.notify();
        }
        self.follow_media_volume(window, cx);
        self.mount_trash(window, cx);
        if let Some(host) = &self.trash {
            #[cfg(test)]
            crate::state::constructor_fixture::configure_monitor(&host.pane, cx);
            host.pane.update(cx, |pane, cx| pane.watch(cx));
        }
        #[cfg(not(test))]
        for side in 0..2 {
            if self.panes[side].is_some() {
                self.archive_ask_formats(side, cx);
            }
        }
        self.start_update_polling(window, cx);
        #[cfg(not(test))]
        self.follow_plugins(window, cx);
    }
}

#[cfg(test)]
#[path = "first_frame_tests.rs"]
mod tests;
