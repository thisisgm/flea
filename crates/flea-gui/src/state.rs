#[path = "state_layout.rs"]
mod layout;
#[path = "state_pane.rs"]
mod pane;

use crate::{
    backend::{Backend, Failure},
    ipc::server::Event,
    list::seam::Seam,
    window::{
        composition::{Labels, Slots},
        first_frame::FirstFrame,
        lifecycle::{Lifecycle, Phase},
        locale::{self, Snapshot},
        pane::PaneHost,
        startup::{Launch, View},
        startup_work::StartupWork,
    },
};
use gpui::{Context, FocusHandle, SharedString, Task, Window};

pub struct Shell {
    pub(crate) agent: crate::agent::AgentState,
    pub(crate) capture: crate::capture::Capture,
    pub(crate) visual: crate::visual::Visual,
    pub(crate) name_tip: crate::name_tip::Owner,
    pub(crate) presentation: crate::window::frame_feedback::Presentation,
    pub launch: Launch,
    pub slots: Slots,
    pub(crate) strip: crate::tabs::host::Host,
    pub(crate) chrome: crate::path::join::Chrome,
    pub(crate) chrome_move: crate::window::chrome_move::Gesture,
    pub lifecycle: Lifecycle,
    pub view: View,
    pub focus_side: usize,
    /// The rename band's Grow per side, set once per render so every list frame of that side agrees.
    pub grows: [crate::list::pane::Grow; 2],
    /// The refusal band per side as the last render drew it: RenameField.qml's errorHeight, in every view.
    pub bands: [f32; 2],
    pub keyboard: crate::window::input::Keyboard,
    pub input: crate::input::focus::Focus,
    pub(crate) panes: [Option<PaneHost>; 2],
    pub(crate) surfaces: [crate::window::surfaces::Surfaces; 2],
    pub(crate) settings: crate::window::settings::Host,
    pub(crate) menu: crate::g2::context_menus::join::Joined,
    pub(crate) plugins: crate::g2::plugins::Join,
    pub(crate) user_keys: crate::window::user_keys::Join,
    pub(crate) operations: crate::g2::file_ops::join::Sessions,
    pub(crate) rename: crate::window::rename::Join,
    pub(crate) properties: Option<crate::window::properties::Open>,
    pub(crate) clipboard: crate::g2::file_clipboard::join::Joined,
    pub(crate) overlay: Option<gpui::Entity<crate::g2::file_ops::host::Overlay>>,
    pub(crate) quick_look: Option<crate::window::quick_look::Host>,
    pub(crate) output: crate::window::output::Join,
    pub(crate) permissions: crate::window::permissions::Join,
    pub(crate) trash: Option<crate::g2::trash_browser::join::TrashHost>,
    pub(crate) rail: Option<crate::window::rail::Join>,
    /// Live compositor rounding, square until it is readable; visual scenes can override it.
    pub(crate) corner: f32,
    pub(crate) locale: Snapshot,
    pub(crate) labels: Labels,
    pub(crate) path_labels: [SharedString; 2],
    pub(crate) focus: FocusHandle,
    pub(crate) seam: Seam,
    pub(crate) ipc_events: Option<async_channel::Receiver<Event>>,
    pub(crate) _ipc_reader: Option<Task<()>>,
    pub(crate) pending_ipc: Vec<Event>,
    pub(crate) ipc_watch_timer: Option<Task<()>>,
    /// Set once Frame 1 is on screen, or the fallback gave up waiting for it; a pane opened later starts settled.
    pub(crate) first_frame: FirstFrame,
    /// True until the first listing answers; calls meanwhile are refused at once, never queued.
    pub(crate) ipc_cold: bool,
    pub(crate) _locale_reader: Option<Task<()>>,
    pub(crate) locale_service: Option<locale::Service>,
    pub(crate) presentation_service: Option<crate::presentation::Service>,
    pub(crate) _presentation_reader: Option<Task<()>>,
    pub(crate) font_key: Option<(
        crate::presentation::Fonts,
        flea::ui_logic_settings_pages::textsize::Stored,
    )>,
    _app_quit: Option<gpui::Subscription>,
    pub(crate) dual_focus: crate::dual::focus::Focus,
    pub(crate) dual_pending: bool,
    pub(crate) dual_written: Option<String>,
    pub(crate) dual_drag: Option<crate::dual::Drag>,
    pub(crate) dual_hover: bool,
    pub(crate) list_preview: crate::window::list_preview::Divider,
    pub(crate) sidebar: crate::window::sidebar_edge::SidebarEdge,
    pub(crate) dual_blur: Option<gpui::Subscription>,
    pub(crate) deadlines: [Option<(usize, Task<()>)>; 2],
    /// The one wake at local midnight while Highlight today's dates is on.
    pub(crate) midnight: Option<Task<()>>,
    pub(crate) opener: [crate::window::dispatch::opener::Lane; 2],
    pub(crate) run_card: Option<crate::window::run_card::Open>,
    pub(crate) open_with: Option<crate::window::open_with::Open>,
    /// Each side's menu id of a flyout application launch whose answer is still out.
    pub(crate) open_with_launch: [Option<u64>; 2],
    pub(crate) device_release: crate::window::devices::Pending,
}

pub(crate) use crate::window::locale::labels;

impl Shell {
    pub fn new(
        launch: Launch,
        locale: Snapshot,
        events: async_channel::Receiver<Event>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut shell =
            Self::new_with_work(launch, StartupWork::default(), locale, events, window, cx);
        shell.start_after_first_frame(window, cx);
        shell
    }

    /// The services no first frame draws wait for `start_after_first_frame`, which the caller arms.
    pub(crate) fn new_with_work(
        launch: Launch,
        mut work: StartupWork,
        locale: Snapshot,
        events: async_channel::Receiver<Event>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let capture = crate::capture::Capture::new(window, cx);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let seam = Seam::new();
        seam.window_opened();
        let view = launch.settings.view;
        let focus_side = launch.focus;
        let path_labels = launch.paths.clone().map(SharedString::from);
        let mut dual_focus = crate::dual::focus::Focus::new(cx);
        dual_focus.last_side = usize::from(
            launch
                .settings
                .data
                .get("dual")
                .and_then(|v| v.get("focus"))
                .and_then(flea::jsondoc::Json::as_f64)
                == Some(1.),
        );
        let mut shell = Self {
            agent: Default::default(),
            capture,
            visual: crate::visual::Visual::default(),
            name_tip: Default::default(),
            presentation: Default::default(),
            strip: crate::tabs::host::Host::new(&launch.settings, &launch.paths[focus_side]),
            launch,
            view,
            focus_side,
            grows: Default::default(),
            bands: Default::default(),
            keyboard: crate::window::input::Keyboard::default(),
            input: Default::default(),
            path_labels,
            labels: labels(&locale),
            locale,
            focus,
            seam,
            panes: [None, None],
            surfaces: Default::default(),
            menu: Default::default(),
            plugins: Default::default(),
            user_keys: Default::default(),
            overlay: None,
            quick_look: None,
            output: Default::default(),
            permissions: Default::default(),
            operations: Default::default(),
            rename: Default::default(),
            properties: None,
            clipboard: Default::default(),
            settings: Default::default(),
            trash: None,
            rail: None,
            corner: crate::g2::settings_pages::seams::COMPOSITOR_CORNER_DEFAULT,
            slots: Slots::default(),
            chrome: Default::default(),
            chrome_move: Default::default(),
            lifecycle: Lifecycle::default(),
            ipc_events: Some(events),
            _ipc_reader: None,
            pending_ipc: Vec::new(),
            ipc_watch_timer: None,
            ipc_cold: true,
            first_frame: FirstFrame::Waiting,
            _locale_reader: None,
            locale_service: None,
            presentation_service: None,
            _presentation_reader: None,
            font_key: None,
            _app_quit: None,
            deadlines: [None, None],
            midnight: None,
            opener: Default::default(),
            run_card: None,
            open_with: None,
            open_with_launch: [None; 2],
            device_release: Default::default(),
            dual_focus,
            dual_pending: false,
            dual_written: None,
            dual_drag: None,
            dual_hover: false,
            list_preview: Default::default(),
            sidebar: Default::default(),
            dual_blur: None,
        };
        // Drains queued folder and settings writes under one bound, completes pending unlock rollbacks, then closes each backend's stdin.
        shell._app_quit = Some(cx.on_app_quit(|shell, cx| {
            shell.quit_drain(cx);
            async {}
        }));
        shell.subscribe_activation(window, cx);
        shell.start_pane_with(0, work.take(0), window, cx);
        if view == View::Dual {
            shell.start_pane_with(1, work.take(1), window, cx);
        }
        shell.restore_tabs();
        shell.follow_tab_drags(window, cx);
        work.mount_rail_seed();
        shell.mount_rail(cx);
        work.follow_rail(&mut shell, cx);
        shell.start_ipc_reader(window, cx);
        if shell.panes[0].as_ref().is_some_and(|host| host.stopped) {
            shell.ensure_ipc_reader(window, cx);
        }
        shell.follow_frame_feedback(window, cx);
        shell.follow_agent_revision(window, cx);
        shell.start_plugins(window, cx);
        if let Some(device) = shell.launch.unlock.take() {
            shell.open_unlock_device(&device, window, cx);
        }
        if shell.launch.open_trash {
            shell.open_startup_trash(window, cx);
        }
        shell
    }

    /// Whether initial async startup queries (filesystem, formats, Trash monitor, user keys, rail, plugins, and headless clip watch) have settled.
    pub fn startup_settled(&self, side: usize, cx: &gpui::App) -> bool {
        let has_display = ["WAYLAND_DISPLAY", "DISPLAY"]
            .iter()
            .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()));
        self.startup_settled_for(side, has_display, cx)
    }

    pub(crate) fn startup_settled_for(
        &self,
        side: usize,
        has_display: bool,
        cx: &gpui::App,
    ) -> bool {
        let fs_settled = self
            .surfaces
            .get(side)
            .is_some_and(|surface| surface.filesystem.answered);
        let formats_settled = self
            .operations
            .archive
            .formats
            .get(side)
            .is_none_or(|formats| !formats.asked || formats.known);
        let trash_settled = self
            .trash
            .as_ref()
            .is_none_or(|host| host.pane.read(cx).monitor_settled());
        let user_keys_settled = self.user_keys.startup_settled();
        let rail_settled = self.rail.as_ref().is_none_or(|join| {
            let devices = join.devices.read(cx);
            if join.host.read(cx).rail.shown() {
                join.places.read(cx).is_loaded()
                    && devices.startup_settled()
                    && join
                        .network
                        .as_ref()
                        .is_none_or(crate::window::network::Network::startup_settled)
            } else {
                devices.readers_idle()
                    && join
                        .network
                        .as_ref()
                        .is_none_or(crate::window::network::Network::tasks_idle)
            }
        });
        let plugins_settled = self
            .plugins
            .host
            .as_ref()
            .is_none_or(|host| host.read(cx).startup_settled());
        let clip_settled = has_display || self.clipboard.board.watch_replied_all();
        fs_settled
            && formats_settled
            && trash_settled
            && user_keys_settled
            && rail_settled
            && plugins_settled
            && clip_settled
    }

    /// Whether async path-bar jump and history queries on this pane have finished.
    pub fn path_queries_idle(&self, side: usize) -> bool {
        self.chrome.jumps.get(side).copied().unwrap_or(0) == 0 && self.chrome.waiting == 0
    }

    pub fn set_view(&mut self, view: View, window: &mut Window, cx: &mut Context<Self>) {
        if self.lifecycle.phase() != Phase::Open {
            return;
        }
        if self.view != view {
            self.cancel_pending_input();
        }
        if (self.view == View::Dual) != (view == View::Dual)
            || (self.dual_pending && view != View::Dual)
        {
            self.user_keys.goto.cancel();
        }
        if self.defer_grid_view(view, window) {
            cx.notify();
            return;
        }
        self.apply_view(view, window, cx);
    }

    /// Lands the destination only after the Grid has complete coverage or a complete error surface.
    pub(crate) fn apply_view(&mut self, view: View, window: &mut Window, cx: &mut Context<Self>) {
        for host in self.panes.iter_mut().flatten() {
            host.input.cancel(&mut host.selected, &mut host.pane.cursor);
            host.input.frame = None;
            host.input.drawn = None;
            host.input.press = None;
            host.input.pulled = None;
        }
        if self.view != view {
            self.list_preview_cancel(cx);
            self.presentation.invalidate();
        }
        let previous = self.view;
        if view != View::Dual {
            self.view = view;
        }
        self.leave_grid(previous, window, cx);
        if view == View::Dual {
            self.request_dual(window, cx);
        } else {
            self.dual_pending = false;
            self.view = view;
            self.set_focus_side(0);
            self.keyboard.context = flea::keys::Context::Listing;
            self.focus_rail(false, cx);
            if !self.card_holds_keyboard(cx) {
                window.focus(&self.focus, cx);
            }
            self.dual_cancel(cx);
            self.settle_swap(window, cx);
            self.dual_retire_arm(window, cx);
        }
        if (previous == View::List) != (view == View::List) {
            self.outline_mode(view, window, cx);
        }
        self.sync_columns(window, cx);
        self.sync_trash_presentation(window, cx);
        for side in 0..2 {
            self.retick_feedback(side, window, cx);
        }
        cx.notify();
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "state_constructor_fixture.rs"]
pub(crate) mod constructor_fixture;
