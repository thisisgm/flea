use crate::{
    backend::{Backend, Event, Failure},
    navigation::{Command, Refusal},
    state::Shell,
};
use gpui::{Context, Window};
use std::time::{Duration, Instant};

const RESTART_LIMIT: usize = 3;
const RESTART_WINDOW: Duration = Duration::from_secs(10);
// Let an unrelated garbled line pass if the requested listing pair still arrives.
const GARBLED_GRACE: Duration = Duration::from_millis(250);

impl Shell {
    pub(super) fn respawn_pane_backend(
        &mut self,
        side: usize,
        target_path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<bool, Refusal> {
        let Some(host) = self.panes[side].as_mut().filter(|host| host.stopped) else {
            return Ok(false);
        };
        let now = Instant::now();
        host.restarts
            .retain(|&at| now.duration_since(at) < RESTART_WINDOW);
        if host.restarts.len() >= RESTART_LIMIT {
            let error = Failure {
                key: "window.backend_report",
                detail:
                    "The backend restarted three times in 10 seconds. Wait 10 seconds and retry."
                        .into(),
            };
            host.record_error(error, &self.locale);
            let text = host.status.clone();
            self.status_note(&text, cx);
            cx.notify();
            return Ok(false);
        }

        let retry = target_path == super::state_reload::retry_target(host);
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
        let opened = if retry {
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
        let Some(listing) = host
            .nav
            .take()
            .into_iter()
            .find_map(|command| match command {
                Command::List(listing) => Some(listing),
                _ => None,
            })
        else {
            return Ok(false);
        };

        host.restarts.push_back(now);
        let virtual_place = listing.path.starts_with("plugin://");
        let started = if virtual_place {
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
            if virtual_place {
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

    pub(super) fn arm_garbled_wait(
        &mut self,
        side: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.panes[side].as_mut().filter(|host| host.pane.busy()) else {
            return;
        };
        let request = host.pane.list_requests;
        if host
            .garbled_wait
            .as_ref()
            .is_some_and(|(id, _)| *id == request)
        {
            return;
        }
        host.garbled_wait = Some((
            request,
            cx.spawn_in(window, async move |shell, cx| {
                cx.background_executor().timer(GARBLED_GRACE).await;
                let _ = shell.update_in(cx, |shell, window, cx| {
                    let Some(host) = shell.panes[side].as_mut() else {
                        return;
                    };
                    host.garbled_wait = None;
                    if host.pane.list_requests == request && host.pane.busy() {
                        shell.receive(
                            side,
                            Event::Refused {
                                operation: "parse-swap".into(),
                                path: String::new(),
                                message: String::new(),
                                mode: 0,
                            },
                            window,
                            cx,
                        );
                    }
                });
            }),
        ));
    }
}
