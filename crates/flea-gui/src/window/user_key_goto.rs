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
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

type Job = Box<dyn FnOnce() + Send>;

#[derive(Default)]
pub(crate) struct Pending {
    delivery: Option<(usize, Task<()>)>,
    worker: Option<async_channel::Sender<Job>>,
}

impl Pending {
    pub(crate) fn cancel_side(&mut self, side: usize) {
        if self
            .delivery
            .as_ref()
            .is_some_and(|(target, _)| *target == side)
        {
            self.delivery = None;
        }
    }

    fn submit(
        &mut self,
        check: impl FnOnce() -> io::Result<bool> + Send + 'static,
    ) -> io::Result<async_channel::Receiver<io::Result<bool>>> {
        if self.worker.is_none() {
            let (send, receive) = async_channel::bounded::<Job>(1);
            std::thread::Builder::new()
                .name("flea-goto".into())
                .spawn(move || {
                    while let Ok(job) = receive.recv_blocking() {
                        job();
                    }
                })?;
            self.worker = Some(send);
        }
        let (reply, receive) = async_channel::bounded(1);
        let job = Box::new(move || {
            if !reply.is_closed() {
                let _ = reply.try_send(check());
            }
        });
        // One syscall can stay blocked, so retain only the newest check waiting behind it.
        self.worker
            .as_ref()
            .expect("started goto worker")
            .force_send(job)
            .map_err(|_| io::Error::other("folder shortcut worker stopped"))?;
        Ok(receive)
    }
}

impl Shell {
    pub(super) fn goto_user_key(
        &mut self,
        raw: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let home = std::env::var_os("HOME");
        self.check_user_goto(raw, home.as_deref(), check_destination, window, cx);
    }

    fn check_user_goto(
        &mut self,
        raw: String,
        home: Option<&OsStr>,
        check: impl FnOnce(&Path, Option<&Path>) -> io::Result<bool> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_keys.goto.delivery = None;
        let side = self.focus_side;
        if self.listing_covered(side, cx) {
            return;
        }
        let Some(host) = &self.panes[side] else {
            return;
        };
        let Some(target) = expand(&raw, home) else {
            let reason = if home.is_some() {
                self.locale.catalog.tr("feedback.os.invalid_input")
            } else {
                self.locale.catalog.tr("feedback.os.not_found")
            };
            self.goto_error(&raw, &format!("HOME: {reason}"), cx);
            return;
        };
        let pane = host.pane.identity();
        let listing_request = host.pane.list_requests;
        let search_generation = host.pane.swap.session.generation();
        let tab = self.active_tab_identity(side);
        let here = (host.nav.showing(&host.pane, host.pane.path())
            && !host.recent.on
            && !host.search.owner.active())
        .then(|| bytename::exact(host.pane.path()))
        .filter(|path| path.is_absolute());
        let path = bytename::path_text(&target).into_owned();
        let checked = match self
            .user_keys
            .goto
            .submit(move || check(&target, here.as_deref()))
        {
            Ok(checked) => checked,
            Err(error) => {
                self.goto_io_error(&raw, &error, cx);
                return;
            }
        };
        let task = cx.spawn_in(window, async move |this, cx| {
            let checked = checked.recv().await;
            let _ = this.update_in(cx, |shell, window, cx| {
                shell.user_keys.goto.delivery = None;
                if shell.lifecycle.phase() != Phase::Open
                    || (side == 1 && shell.view != View::Dual)
                    || shell.listing_covered(side, cx)
                    || shell.active_tab_identity(side) != tab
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
                    Ok(Ok(false)) => {
                        let _ = shell.step(side, Step::OpenPlace(path), window, cx);
                    }
                    Ok(Err(error)) => shell.goto_io_error(&raw, &error, cx),
                    Ok(Ok(true)) | Err(_) => {}
                }
            });
        });
        self.user_keys.goto.delivery = Some((side, task));
    }

    fn goto_io_error(&mut self, path: &str, error: &io::Error, cx: &mut Context<Self>) {
        let reason = errors::clause(&flea::error::io_message(error), &self.locale.catalog);
        self.goto_error(path, &reason, cx);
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
    let expanded = if raw.starts_with('/') {
        PathBuf::from(raw)
    } else {
        let mut home = PathBuf::from(home?);
        if !home.is_absolute() {
            return None;
        }
        if let Some(tail) = raw.strip_prefix("~/") {
            home.push(tail.trim_start_matches('/'));
        }
        home
    };
    Some(bytename::exact(crate::path::normalize(
        &bytename::path_text(&expanded),
    )))
}

fn directory_identity(path: &Path) -> io::Result<(u64, u64)> {
    // Resolving "." checks search permission as well as the read permission checked by read_dir.
    let stat = std::fs::metadata(path.join("."))?;
    Ok((stat.dev(), stat.ino()))
}

fn check_destination(target: &Path, here: Option<&Path>) -> io::Result<bool> {
    let target_id = directory_identity(target)?;
    std::fs::read_dir(target)?.next().transpose()?;
    Ok(here.is_some_and(|here| target == here || directory_identity(here).ok() == Some(target_id)))
}

#[cfg(test)]
#[path = "user_key_goto_tests.rs"]
mod tests;
