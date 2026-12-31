use super::{host::service_seeded, Host};
use crate::state::Shell;
use flea::ui_logic_plugin_settings::contributions;
use gpui::{Context, Entity, Subscription, Window};

#[derive(Default)]
pub(crate) struct Join {
    pub host: Option<Entity<Host>>,
    observers: Vec<Subscription>,
    pub(super) rail: super::rail::Rail,
    pub(super) routes: [Option<gpui::Task<()>>; 2],
    /// A plugin action's open input card.
    pub(crate) input: Option<super::input::Open>,
    /// The Tailnet's machines as the host last heard them, for menus and drags that hold no app context.
    pub(crate) tailnet: super::tailnet::Peers,
    /// Each pane's machine waiting for Tailscale to say it is online now; a newer choice there drops it.
    pub(crate) tailnet_checks: [Option<gpui::Task<()>>; 2],
    start_fallback: Option<gpui::Task<()>>,
}

/// Fallback delay for X11/headless windows where Wayland frame presentation feedback never fires;
/// Wayland windows start the plugin host immediately after Frame 1 presents and cancel this task.
const START_DELAY: std::time::Duration = std::time::Duration::from_millis(400);

impl Shell {
    /// A new window follows the app-wide owner once its own build has returned.
    pub(crate) fn start_plugins(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A folder icon answered before the owner attaches still has to wake this window.
        self.plugin_file_icons_sync(window, cx);
        self.plugin_emblems_sync(window, cx);
        if cx.has_global::<super::host::Service>() {
            self.follow_plugins(window, cx);
            return;
        }
        self.plugins.start_fallback = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(START_DELAY).await;
            let _ = this.update_in(cx, |shell, window, cx| shell.follow_plugins(window, cx));
        }));
    }

    pub(crate) fn follow_plugins(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.plugins.start_fallback = None;
        if self.plugins.host.is_some() {
            return;
        }
        let host = service_seeded(Some(&self.launch.settings.data), cx);
        self.plugins.observers.push(cx.subscribe_in(
            &host,
            window,
            |shell, _, _: &super::Closed, _, cx| {
                if let Some(view) = &shell.settings.plugins.pane {
                    view.update(cx, |view, cx| view.backend_failed(cx));
                }
            },
        ));
        self.plugins.observers.push(cx.subscribe_in(
            &host,
            window,
            |shell, _, line: &super::WireLine, _, cx| {
                shell.user_keys_listed(&line.0);
                shell.settings_plugins_reply(&line.0, cx);
            },
        ));
        self.plugins
            .observers
            .push(cx.observe_in(&host, window, |shell, host, window, cx| {
                let host = host.read(cx);
                let air_enabled = airdrop_enabled(host);
                let contributions = host
                    .plugins
                    .iter()
                    .filter(|p| host.healthy(p))
                    .flat_map(|p| contributions::menu_actions(&p.manifest).unwrap_or_default())
                    .collect();
                shell.plugins.tailnet = host.tailnet.peers.clone();
                shell.airdrop_plugin_changed(air_enabled, window, cx);
                shell.menu.actions.set_contributions(contributions);
                shell.user_keys_changed(window, cx);
                shell.rail_tail(cx);
                shell.plugin_rail_poll(cx);
                shell.plugin_file_icons_sync(window, cx);
                shell.plugin_emblems_sync(window, cx);
                let failed_place = shell.plugin_places_changed(cx);
                shell.refresh_menu(window, cx);
                if failed_place {
                    cx.notify();
                }
            }));
        self.settings.plugins.airdrop_enabled = airdrop_enabled(host.read(cx));
        self.plugins.tailnet = host.read(cx).tailnet.peers.clone();
        self.plugins.host = Some(host);
        self.rail_tail(cx);
        self.plugin_rail_poll(cx);
        self.plugin_file_icons_sync(window, cx);
        self.plugin_emblems_sync(window, cx);
        self.user_keys_changed(window, cx);
    }

    /// Saved plugin settings changed: the owner rescans and an open Plugins card relists.
    pub(crate) fn plugins_settings_changed(&mut self, cx: &mut Context<Self>) {
        if let Some(host) = &self.plugins.host {
            host.update(cx, |host, cx| host.refresh_on_demand(cx));
        }
        if let Some(view) = &self.settings.plugins.pane {
            view.update(cx, |view, cx| view.refresh(cx));
        }
    }
}

fn airdrop_enabled(host: &Host) -> bool {
    host.plugins.iter().any(|plugin| {
        plugin.manifest.id == flea::ui_logic_plugin_settings::builtin::AIRDROP
            && host.healthy(plugin)
    })
}
