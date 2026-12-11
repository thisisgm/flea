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
}
