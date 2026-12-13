use super::navigate::Step;
use crate::{
    backend::{Backend, Failure},
    navigation::{Command, Refusal},
    state::Shell,
};
use gpui::{Context, Window};
use std::time::{Duration, Instant};

const RESTART_LIMIT: usize = 3;
const RESTART_WINDOW: Duration = Duration::from_secs(10);

impl Shell {
    pub(super) fn respawn_pane_backend(
        &mut self,
        side: usize,
        step: Step,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<bool, Refusal> {
        if self.lifecycle.phase() != super::lifecycle::Phase::Open {
            return Ok(false);
        }
        let Some(host) = self.panes[side].as_mut().filter(|host| host.stopped) else {
            return Ok(false);
        };
        let retry = matches!(step, Step::Retry | Step::Reload);
        let recent_retry = retry && host.recent.on;
        let recent_back = host.recent.on && matches!(step, Step::Back | Step::MouseBack | Step::Up);
        let retry_target = super::state_reload::retry_target(host);
        let target_path = match &step {
            Step::Open(path) | Step::OpenPlace(path) => path.as_str(),
            Step::Retry | Step::Reload => retry_target,
            _ if recent_back => host.recent.from.as_str(),
            _ => return Ok(false),
        };
        let same_target = target_path == retry_target;
        let target_path = target_path.to_owned();
        let now = Instant::now();
        host.restarts
            .retain(|&at| now.duration_since(at) < RESTART_WINDOW);
        if host.restarts.len() >= RESTART_LIMIT {
            // Catalogs use the plural forms for exactly 10 seconds.
            let error = Failure {
                key: "window.backend_restart_limit",
                detail: RESTART_WINDOW.as_secs().to_string(),
            };
            host.record_error(error, &self.locale);
            let text = host.status.clone();
            self.status_note(&text, cx);
            cx.notify();
            return Ok(false);
        }

        let recent_order = host.nav.order;
        host.reader = None;
        host.backend = None;
        host.pane.fail("backend", "", "", 0, host.pane.now());
        host.nav.after_failure(&mut host.pane, "backend");
        host.nav.take();
        host.nav.watch.clear();
        host.nav.anchor = None;
        host.nav.gate.paths_pending = false;
        host.outline_request = None;
        host.watch_task = None;
        host.garbled_wait = None;
        host.pane.greatest_listing = 0;
        let opened = if recent_retry {
            host.nav.order = recent_order;
            host.pane.swap.end(host.pane.now(), "recent");
            host.nav
                .list_paths(&mut host.pane, &host.recent.paths, false)
        } else if recent_back {
            host.close_recent()
        } else if same_target {
            host.nav.open_without_history(
                &mut host.pane,
                &target_path,
                Default::default(),
                None,
                false,
            )
        } else {
            host.nav.open(&mut host.pane, &target_path)
        }?;
        if !opened {
            return Ok(false);
        }
        let Some((listing, paths)) =
            host.nav
                .take()
                .into_iter()
                .find_map(|command| match command {
                    Command::List(listing) => Some((listing, None)),
                    Command::ListPaths(listing, paths) => Some((listing, Some(paths))),
                    _ => None,
                })
        else {
            return Ok(false);
        };

        host.restarts.push_back(now);
        let virtual_place = listing.path.starts_with("plugin://");
        let started = if recent_retry {
            #[cfg(test)]
            if cx
                .try_global::<crate::state::constructor_fixture::Services>()
                .is_some()
            {
                crate::state::constructor_fixture::start_backend(&listing, cx)
            } else {
                Backend::start_idle()
            }
            #[cfg(not(test))]
            Backend::start_idle()
        } else if virtual_place {
            Backend::start_idle()
        } else {
            #[cfg(test)]
            let started = crate::state::constructor_fixture::start_backend(&listing, cx);
            #[cfg(not(test))]
            let started = Backend::start_listing(&listing);
            started
        };
        let backend = match started {
            Ok(backend) => backend,
            Err(error) => {
                self.backend_failed(
                    side,
                    Failure {
                        key: "window.backend_reader",
                        detail: error.to_string(),
                    },
                    false,
                    window,
                    cx,
                );
                self.lifecycle.drained(side);
                cx.notify();
                return Ok(false);
            }
        };
        let replies = backend.replies.clone();
        host.reader = Some(cx.spawn_in(window, async move |shell, cx| {
            while let Ok(event) = replies.recv().await {
                if shell
                    .update_in(cx, |shell, window, cx| {
                        shell.receive(side, event, window, cx)
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
        self.clipboard.board.unwatch(side as u64);
        self.clipboard.board.watch(
            side as u64,
            &crate::g2::file_clipboard::join::PaneWire(Some(&backend)),
        );
        host.backend = Some(backend);
        host.stopped = false;
        host.failure = None;
        host.error = None;
        host.input.queued = None;
        self.lifecycle.restarted(side);
        self.plugin_place_routes(window, cx);
        if let Some(host) = self.panes[side].as_mut() {
            if let Some(paths) = paths {
                host.nav.out.push(Command::ListPaths(listing, paths));
                self.cancel_recent_ask(side, cx);
                self.run_navigation(side, window, cx);
            } else if virtual_place {
                host.nav.out.push(Command::List(listing));
                self.run_navigation(side, window, cx);
            } else {
                super::columns::requested(host, &listing);
                super::state_reload::requested(host);
                host.changed(&self.locale);
                self.cancel_recent_ask(side, cx);
                self.arm_transition(side, window, cx);
                self.arm_listing_wait(side, window, cx);
            }
        }
        #[cfg(not(test))]
        if !self.operations.archive.formats[side].known {
            self.operations.archive.formats[side].asked = false;
            self.archive_ask_formats(side, cx);
        }
        cx.notify();
        Ok(true)
    }
}
