//! Listing readiness starts the current window IPC reader.
use super::*;

impl Shell {
    pub(super) fn ipc_focus_view(
        &self,
        host: &crate::window::pane::PaneHost,
        window: &Window,
        cx: &gpui::App,
    ) -> Option<&'static str> {
        Some(self.focus_view(window, cx))
            .filter(|view| !view.is_empty())
            .or_else(|| {
                host.preview
                    .as_ref()
                    .filter(|preview| {
                        preview.read_with(cx, |preview, cx| {
                            preview.visible && preview.focus.contains_focused(window, cx)
                        })
                    })
                    .map(|_| "list")
            })
            // TrashView takes the list stop in v0.3.12, its strip and its rows alike.
            .or_else(|| {
                self.trash
                    .as_ref()
                    .filter(|trash| {
                        let pane = trash.pane.read(cx);
                        pane.view().opened && pane.focus.contains_focused(window, cx)
                    })
                    .map(|_| "list")
            })
            // EY-150: Settings leaves the pane's focusView alone and its close hands the keyboard back to the list.
            .or_else(|| self.settings.opened.then_some("list"))
    }

    pub(super) fn ipc_network_built(&self) -> crate::ipc::rail::NetworkBuilt {
        let shown = crate::window::network::shown(&self.launch.settings.data);
        self.rail
            .as_ref()
            .and_then(|join| join.network.as_ref())
            .map(|network| crate::ipc::rail::NetworkBuilt {
                shown,
                present: true,
                listed: network.listing.answered,
                mountinfo: network.mountinfo_ready,
            })
            .unwrap_or(crate::ipc::rail::NetworkBuilt {
                shown,
                ..Default::default()
            })
    }

    pub(super) fn ipc_preview_active(&self, host: &crate::window::pane::PaneHost) -> bool {
        host.drawn_view == Some(crate::window::startup::View::Columns)
            && host.columns.as_ref().is_some_and(|columns| {
                columns.preview_hosted
                    && columns
                        .area
                        .tracks()
                        .iter()
                        .any(|t| matches!(t.rows, crate::columns::TrackRows::Preview))
            })
    }

    pub(super) fn ipc_share_focused(&self, window: &Window, cx: &gpui::App) -> bool {
        self.rail
            .as_ref()
            .and_then(|rail| rail.network.as_ref())
            .is_some_and(|network| network.shares.read(cx).inside(window, cx))
    }

    pub(super) fn ipc_chrome_glyph(&self, cx: &gpui::App) -> Option<&'static str> {
        self.chrome.view.as_ref().and_then(|chrome| {
            let frame = chrome.read(cx).frame.borrow();
            frame
                .controls
                .iter()
                .position(|control| control.focused)
                .map(|at| crate::path::chrome::GLYPHS[at])
        })
    }

    /// The first listing answered or gave up waiting, so calls from here on reach the window's readers.
    pub(crate) fn ensure_ipc_reader(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.ipc_cold = false;
        self.start_ipc_reader(window, cx);
    }

    pub(crate) fn start_ipc_reader(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(events) = self.ipc_events.take() else {
            return;
        };
        self._ipc_reader = Some(cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = events.recv().await {
                if cx
                    .update(|window, cx| this.update(cx, |shell, cx| shell.ipc(event, window, cx)))
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    /// Flushes stale watched panes on a hidden window before answering an IPC read so the first reply is fresh.
    pub(super) fn defer_hidden_ipc(
        &mut self,
        event: Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Event> {
        const MAX_PENDING_IPC: usize = 32;
        match &event {
            Event::AgentDisconnect { client_id } => {
                self.drop_pending_client(*client_id);
                return Some(event);
            }
            Event::Quit => {
                self.fail_all_pending_ipc(flea::ipc::agent_wire::SHUTDOWN, "Window is closing");
                return Some(event);
            }
            _ => {}
        }
        if window.is_visible() {
            return Some(event);
        }
        if matches!(&event, Event::AgentCall(request) if request.method == "agent.wait") {
            self.flush_hidden_watch(window, cx);
            return Some(event);
        }
        if self.ipc_cold {
            return Some(event);
        }
        if !self.flush_hidden_watch(window, cx) {
            return Some(event);
        }
        if self.pending_ipc.len() >= MAX_PENDING_IPC {
            self.fail_pending_ipc_event(
                event,
                flea::ipc::agent_wire::OVERLOADED,
                "Too many pending requests",
            );
            return None;
        }
        self.pending_ipc.push(event);
        if self.ipc_watch_timer.is_none() {
            self.ipc_watch_timer = Some(cx.spawn_in(window, async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(1500))
                    .await;
                let _ = cx.update(|window, cx| {
                    this.update(cx, |shell, cx| shell.expire_pending_ipc(window, cx))
                });
            }));
        }
        None
    }

    fn drop_pending_client(&mut self, client_id: u64) {
        self.pending_ipc.retain(
            |event| !matches!(event, Event::AgentCall(request) if request.client_id == client_id),
        );
        if self.pending_ipc.is_empty() {
            self.ipc_watch_timer = None;
        }
    }

    fn fail_pending_ipc_event(&self, event: Event, code: i32, message: &str) {
        match event {
            Event::AgentCall(request) => {
                let _ = request
                    .answer
                    .try_send(Err(flea::ipc::agent_wire::Error::new(code, message)));
            }
            Event::Call { answer, .. } => {
                let _ = answer.try_send(crate::ipc::server::Answer {
                    reply: flea::ipc::wire::Reply::error(
                        255,
                        self.locale.catalog.tr("ipc.window_busy"),
                    ),
                    quit: false,
                });
            }
            Event::AgentDisconnect { .. } | Event::Quit => {}
        }
    }

    fn fail_all_pending_ipc(&mut self, code: i32, message: &str) {
        self.ipc_watch_timer = None;
        let queued = std::mem::take(&mut self.pending_ipc);
        for event in queued {
            self.fail_pending_ipc_event(event, code, message);
        }
    }

    fn expire_pending_ipc(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ipc_watch_timer = None;
        if self.pending_ipc.is_empty() {
            return;
        }
        if !self.hidden_watch_inflight() {
            self.flush_pending_ipc(true, window, cx);
            return;
        }
        self.fail_all_pending_ipc(
            flea::ipc::agent_wire::TIMEOUT,
            "Watched folder refresh timed out",
        );
    }

    fn flush_hidden_watch(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        for side in 0..self.panes.len() {
            let fire = {
                let Some(host) = self.panes[side].as_mut() else {
                    continue;
                };
                if host.stopped || host.backend.is_none() || !host.nav.watch.stale {
                    continue;
                }
                let now = host.pane.now();
                host.nav.watch.seen_now(now);
                if host.pane.busy() {
                    false
                } else {
                    host.watch_task = None;
                    host.prepare_grid_anchor();
                    host.nav.fire_watch(&mut host.pane, &host.selected, now)
                }
            };
            if fire {
                self.run_navigation(side, window, cx);
            }
            self.arm_watch(side, window, cx);
        }
        self.hidden_watch_inflight()
    }

    fn hidden_watch_inflight(&self) -> bool {
        self.panes.iter().flatten().any(|host| {
            !host.stopped
                && host.backend.is_some()
                && (host.pane.swap.watched() || host.nav.awaits_names())
        })
    }

    pub(crate) fn flush_pending_ipc(
        &mut self,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pending_ipc.is_empty() || (!force && self.hidden_watch_inflight()) {
            return;
        }
        self.ipc_watch_timer = None;
        let queued = std::mem::take(&mut self.pending_ipc);
        for event in queued {
            self.dispatch_ipc(event, window, cx);
        }
    }
}
