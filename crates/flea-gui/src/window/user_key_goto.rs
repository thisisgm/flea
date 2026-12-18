//! Resolve a custom folder shortcut off the UI thread and apply it to its original pane.
use super::{lifecycle::Phase, navigate::Step, startup::View};
use crate::state::Shell;
use flea::{
    bytename,
    ui_logic_status_feedback::{errors, status::Hint},
};
use gpui::{Context, Task, Window};
use std::{
    ffi::OsStr,
    io,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub(crate) struct Pending(Option<(usize, Task<()>)>);

impl Pending {
    pub(crate) fn cancel_side(&mut self, side: usize) {
        if self.0.as_ref().is_some_and(|(target, _)| *target == side) {
            self.0 = None;
        }
    }
}

impl Shell {
    pub(super) fn goto_user_key(
        &mut self,
        raw: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.check_user_goto(
            raw,
            |target, worker| worker.spawn(async move { check_directory(&target).map(|()| target) }),
            window,
            cx,
        );
    }

    fn check_user_goto(
        &mut self,
        raw: String,
        check: impl FnOnce(PathBuf, &gpui::BackgroundExecutor) -> Task<io::Result<PathBuf>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Dropping the old task suppresses its delivery even if its filesystem call is still out.
        self.user_keys.goto.0 = None;
        let side = self.focus_side;
        let Some(host) = &self.panes[side] else {
            return;
        };
        let home = std::env::var_os("HOME");
        let Some(target) = expand(&raw, home.as_deref()) else {
            let reason = if home.is_some() {
                "feedback.os.invalid_input"
            } else {
                "feedback.os.not_found"
            };
            let reason = self.locale.catalog.tr(reason);
            self.goto_error(&raw, &format!("HOME: {reason}"), cx);
            return;
        };
        let pane = host.pane.identity();
        let listing_request = host.pane.list_requests;
        let search_generation = host.pane.swap.session.generation();
        let checked = check(target, cx.background_executor());
        let task = cx.spawn_in(window, async move |this, cx| {
            let checked = checked.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                if shell.lifecycle.phase() != Phase::Open || (side == 1 && shell.view != View::Dual)
                {
                    return;
                }
                let Some(host) = &shell.panes[side] else {
                    return;
                };
                if host.pane.identity() != pane
                    || host.pane.list_requests != listing_request
                    || host.pane.swap.session.generation() != search_generation
                {
                    return;
                }
                match checked {
                    Ok(path) => {
                        let here = bytename::text_path(host.pane.path());
                        if path == here.as_ref() && host.nav.showing(&host.pane, host.pane.path()) {
                            return;
                        }
                        let path = bytename::path_text(&path).into_owned();
                        let _ = shell.step(side, Step::OpenPlace(path), window, cx);
                    }
                    Err(error) => {
                        let reason =
                            errors::clause(&flea::error::io_message(&error), &shell.locale.catalog);
                        shell.goto_error(&raw, &reason, cx);
                    }
                }
            });
        });
        self.user_keys.goto.0 = Some((side, task));
    }

    fn goto_error(&mut self, path: &str, reason: &str, cx: &mut Context<Self>) {
        let text = self
            .locale
            .catalog
            .tr_args("places.favorite.open_failed", &[path, reason]);
        self.status_messages(cx, |messages, now| {
            messages.say(&text, true, "", Hint::None, now)
        });
        cx.notify();
    }
}

fn expand(raw: &str, home: Option<&OsStr>) -> Option<PathBuf> {
    if raw.starts_with('/') {
        return Some(PathBuf::from(raw));
    }
    let mut home = PathBuf::from(home?);
    if !home.is_absolute() {
        return None;
    }
    if let Some(tail) = raw.strip_prefix("~/") {
        home.push(tail.trim_start_matches('/'));
    }
    Some(home)
}

fn check_directory(path: &Path) -> io::Result<()> {
    // Resolving "." checks search permission as well as the read permission checked by read_dir.
    std::fs::metadata(path.join("."))?;
    std::fs::read_dir(path)?.next().transpose()?;
    Ok(())
}

#[cfg(test)]
#[path = "user_key_goto_tests.rs"]
mod tests;
