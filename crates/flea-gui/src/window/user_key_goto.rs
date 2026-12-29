//! Resolve a custom folder shortcut off the UI thread and apply it to its original pane.
use super::{lifecycle::Phase, navigate::Step, paste_offer::Armed, startup::View};
use crate::state::Shell;
use flea::{
    bytename,
    ui_logic_status_feedback::{errors, status::Hint},
};
use gpui::{Context, Task, Window};
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::{
    ffi::OsStr,
    io,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};

type Job = Box<dyn FnOnce() + Send>;
type Identity = (u64, u64);

/// What a check answers for: the pane, tab, listing and search it started on, and the side focused then.
#[derive(PartialEq, Eq)]
pub(super) struct Seat {
    focus: usize,
    pane: u64,
    tab: Option<u64>,
    listing_request: usize,
    search_generation: crate::pane::swap::Generation,
    search_mode: flea::ui_logic_file_search::Mode,
}

const MAX_WORKERS: usize = 4;
const HERE_TIMEOUT: Duration = Duration::from_millis(50);

struct Worker {
    inbox: async_channel::Sender<Job>,
    busy: Arc<AtomicBool>,
}

#[derive(Default)]
pub(crate) struct Pending {
    delivery: Option<(usize, Task<()>)>,
    // A paste gesture still waiting to learn whether files answer it; it never stands beside a delivery.
    armed: Option<Armed>,
    workers: Vec<Worker>,
}

impl Pending {
    pub(crate) fn cancel(&mut self) {
        self.delivery = None;
        self.armed = None;
    }

    pub(super) fn arm(&mut self, armed: Armed) {
        self.armed = Some(armed);
    }

    /// The side's own waiting paste; another side's newer one stays.
    pub(crate) fn take_armed(&mut self, side: usize) -> Option<Armed> {
        self.armed.take_if(|armed| armed.side == side)
    }

    pub(crate) fn cancel_side(&mut self, side: usize) {
        self.take_armed(side);
        if self
            .delivery
            .as_ref()
            .is_some_and(|(target, _)| *target == side)
        {
            self.delivery = None;
        }
    }

    #[cfg(test)]
    pub(crate) fn idle(&self) -> bool {
        self.delivery.is_none()
    }

    /// Whether a shortcut's folder is still being checked.
    #[cfg(test)]
    pub(crate) fn waiting(&self) -> bool {
        self.delivery.is_some()
    }

    #[cfg(test)]
    pub(super) fn at_rest(&self) -> bool {
        let busy = |worker: &Worker| worker.busy.load(Ordering::Acquire);
        !self.workers.iter().any(busy)
    }

    /// Holds the one delivery in flight; a newer check or any cancel drops it.
    pub(super) fn deliver(&mut self, side: usize, task: Task<()>) {
        self.delivery = Some((side, task));
    }

    pub(super) fn submit(&mut self, job: Job) -> io::Result<()> {
        self.workers.retain(|worker| !worker.inbox.is_closed());
        let worker = if let Some(worker) = self
            .workers
            .iter()
            .find(|worker| !worker.busy.load(Ordering::Acquire))
        {
            worker
        } else {
            if self.workers.len() >= MAX_WORKERS {
                return Err(io::ErrorKind::WouldBlock.into());
            }
            let (inbox, jobs) = async_channel::bounded::<Job>(1);
            let busy = Arc::new(AtomicBool::new(false));
            let running = busy.clone();
            std::thread::Builder::new()
                .name("flea-goto".into())
                .spawn(move || {
                    while let Ok(job) = jobs.recv_blocking() {
                        job();
                        running.store(false, Ordering::Release);
                    }
                })?;
            self.workers.push(Worker { inbox, busy });
            self.workers.last().expect("started goto worker")
        };
        // A slot stays busy until its syscall returns, even after its delivery was dropped.
        worker.busy.store(true, Ordering::Release);
        worker
            .inbox
            .try_send(job)
            .map_err(|_| io::Error::other("folder shortcut worker stopped"))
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
        self.check_user_goto(
            raw,
            home.as_deref(),
            (check_destination, directory_identity),
            window,
            cx,
        );
    }

    fn check_user_goto(
        &mut self,
        raw: String,
        home: Option<&OsStr>,
        (check, identify): (
            impl FnOnce(&Path) -> io::Result<Identity> + Send + 'static,
            impl FnOnce(&Path) -> io::Result<Identity> + Send + 'static,
        ),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_keys.goto.cancel();
        let side = self.focus_side;
        if self.goto_covered(side, window, cx) {
            return;
        }
        let Some(host) = &self.panes[side] else {
            return;
        };
        if host.search.owner.typing() {
            return;
        }
        let Some(target) = expand(&raw, home) else {
            let reason = if home.is_some() {
                self.locale.catalog.tr("feedback.os.invalid_input")
            } else {
                self.locale.catalog.tr("feedback.os.not_found")
            };
            self.goto_error(&raw, &format!("HOME: {reason}"), cx);
            return;
        };
        let here = (!host.recent.on && !host.search.owner.active())
            .then(|| host.nav.displayed_folder(&host.pane))
            .flatten()
            .filter(|path| path.starts_with('/'))
            .map(crate::path::normalize)
            .map(|path| bytename::exact(&path));
        if here.as_ref() == Some(&target) {
            return;
        }
        let Some(seat) = self.goto_seat(side) else {
            return;
        };
        let path = bytename::path_text(&target).into_owned();
        let (verified, target_result) = async_channel::bounded(1);
        let (compared, alias_result) = async_channel::bounded(1);
        let listed_identity = here.as_ref().and(host.pane.folder_identity);
        let compare = here.is_some() && listed_identity.is_none();
        let job = Box::new(move || {
            if verified.is_closed() {
                return;
            }
            match check(&target) {
                Ok(target_id) => {
                    let same = listed_identity == Some(target_id);
                    if verified.try_send(Ok(same)).is_ok()
                        && compare
                        && let Some(here) = here
                        && !compared.is_closed()
                    {
                        let _ = compared.try_send(identify(&here).ok() == Some(target_id));
                    }
                }
                Err(error) => {
                    let _ = verified.try_send(Err(error));
                }
            }
        });
        if let Err(error) = self.user_keys.goto.submit(job) {
            self.goto_io_error(&raw, &error, cx);
            return;
        }
        let task = cx.spawn_in(window, async move |this, cx| {
            let checked = match target_result.recv().await {
                Ok(Ok(_)) if compare => {
                    // Once the target is verified, a dead current mount must not delay the hop.
                    let same = futures_lite::future::or(
                        async { alias_result.recv().await.unwrap_or(false) },
                        async {
                            cx.background_executor().timer(HERE_TIMEOUT).await;
                            false
                        },
                    )
                    .await;
                    Ok(Ok(same))
                }
                result => result,
            };
            let _ = this.update_in(cx, |shell, window, cx| {
                shell.user_keys.goto.cancel();
                if !shell.goto_stands(side, &seat, window, cx) {
                    return;
                }
                match checked {
                    Ok(Ok(false)) => {
                        // A rail row chosen since would have cancelled this check, so none is newer.
                        let _ = shell.step(side, Step::OpenPlace(path), window, cx);
                    }
                    Ok(Err(error)) => shell.goto_io_error(&raw, &error, cx),
                    Ok(Ok(true)) | Err(_) => {}
                }
            });
        });
        self.user_keys.goto.deliver(side, task);
    }

    pub(super) fn goto_seat(&self, side: usize) -> Option<Seat> {
        let host = self.panes[side].as_ref()?;
        Some(Seat {
            focus: self.focus_side,
            pane: host.pane.identity(),
            tab: self.active_tab_identity(side),
            listing_request: host.pane.list_requests,
            search_generation: host.pane.swap.session.generation(),
            search_mode: host.search.owner.session.mode,
        })
    }

    /// Whether the side still shows what the check started on, uncovered, with the focus where it was.
    pub(super) fn goto_stands(
        &self,
        side: usize,
        seat: &Seat,
        window: &Window,
        cx: &Context<Self>,
    ) -> bool {
        self.lifecycle.phase() == Phase::Open
            && (side == 0 || self.view == View::Dual)
            && !self.goto_covered(side, window, cx)
            && self.goto_seat(side).as_ref() == Some(seat)
    }

    fn goto_covered(&self, side: usize, window: &Window, cx: &Context<Self>) -> bool {
        self.modal_card_holds_keyboard(cx)
            || self.quick_look_open(cx)
            || self.held_cover(side, cx).is_some()
            || self.panes[side]
                .as_ref()
                .is_some_and(|host| host.filter.owner.typing() || host.jump.owner.typing())
            || self.rename.edit.is_some()
            || self.path_holds_keyboard(window, cx)
    }

    pub(super) fn goto_io_error(&mut self, path: &str, error: &io::Error, cx: &mut Context<Self>) {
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

fn directory_identity(path: &Path) -> io::Result<Identity> {
    // Resolving "." checks search permission as well as the read permission checked by read_dir.
    let stat = std::fs::metadata(path.join("."))?;
    #[cfg(unix)]
    {
        Ok((stat.dev(), stat.ino()))
    }
    #[cfg(not(unix))]
    {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        path.canonicalize()
            .unwrap_or_else(|_| path.to_path_buf())
            .hash(&mut h);
        Ok((stat.len(), h.finish()))
    }
}

fn check_destination(target: &Path) -> io::Result<Identity> {
    let target_id = directory_identity(target)?;
    std::fs::read_dir(target)?.next().transpose()?;
    Ok(target_id)
}

#[cfg(test)]
#[path = "user_key_goto_tests.rs"]
mod tests;
