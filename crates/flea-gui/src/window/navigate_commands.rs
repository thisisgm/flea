//! Dispatch queued navigation commands and track the correction that reached the backend.
use crate::window::{columns, folder_follow, outline, recent, state_reload, surfaces};
use crate::{navigation::Command, state::Shell};
use gpui::{Context, Window};

impl Shell {
    pub(crate) fn after_paths_release(
        &mut self,
        side: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(host) = self.panes[side].as_mut() {
            host.nav.resume_reread_after_paths(&mut host.pane);
            host.nav.settle(&host.pane, host.pane.now());
        }
        self.settle_size_order(side, window, cx);
        self.run_navigation(side, window, cx);
        self.rows_released(side, window, cx);
        self.flush_pending_ipc(false, window, cx);
    }

    /// Input held for the rows goes first, then a view switch that waited for them, then the watch.
    pub(crate) fn rows_released(
        &mut self,
        side: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replay_queued(side, window, cx);
        self.settle_outline_mode(side, window, cx);
        self.arm_watch(side, window, cx);
    }

    pub(crate) fn run_navigation(
        &mut self,
        side: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.panes.get_mut(side).and_then(Option::as_mut) else {
            return;
        };
        host.prune_jump();
        host.input.selection.sync(&host.selected);
        let commands = host.nav.take();
        if commands.iter().any(|command| {
            matches!(
                command,
                Command::List(_) | Command::ListPaths(..) | Command::Sort { .. }
            )
        }) {
            host.cancel_pending_input();
        }
        let in_place = outline::opens_in_place(&self.launch.settings.data);
        let mut listed = false;
        let fresh = commands
            .iter()
            .any(|command| matches!(command, Command::List(_)));
        for command in &commands {
            crate::navigation::sort::apply_own_patch(&mut self.launch.settings.data, command);
            if matches!(
                command,
                Command::List(_) | Command::ListPaths(..) | Command::Sort { first: None, .. }
            ) {
                host.sizes.size_order_landed(false);
            }
            if let Command::List(listing) | Command::ListPaths(listing, _) = command {
                columns::requested(host, listing);
                listed = true;
                state_reload::requested(host);
                host.changed(&self.locale);
            }
            let Some(sent) = outline::send_navigation(host, command, in_place) else {
                continue;
            };
            if matches!(command, Command::List(_))
                && sent.is_ok()
                && let Some(backend) = &host.backend
            {
                self.surfaces[side]
                    .filesystem
                    .ask_for_listing(&host.pane, backend);
            }
            if matches!(command, Command::Sort { first: Some(_), .. }) && sent.is_ok() {
                host.sizes.size_sort_sent();
            }
            if let Err(error) = sent {
                host.stopped |= error.key == "window.backend_stopped";
                if host.pane.fail("backend", "", "", 0, host.pane.now()) {
                    self.surfaces[side].refuse(surfaces::Refusal {
                        operation: "backend".into(),
                        message: String::new(),
                        mode: 0,
                    });
                }
                host.nav.reset_paths();
                host.cancel_pending_input();
                host.changed(&self.locale);
                host.record_error(error, &self.locale);
                break;
            }
        }
        if !host.nav.has_size_sort() {
            host.sizes.size_sort_abandoned(host.nav.gate.owned());
        }
        if listed {
            let name = self.locale.catalog.tr("places.row.recent");
            self.path_labels[side] = recent::path_label(host, &name);
        }
        if fresh {
            self.cancel_recent_ask(side, cx);
        }
        if listed {
            self.hold_list_preview_navigation(side, window, cx);
            self.arm_transition(side, window, cx);
            self.arm_listing_wait(side, window, cx);
        }
        for path in folder_follow::sorted_folders(&commands) {
            self.follow_folder_sort(side, &path, window, cx);
        }
    }
}
