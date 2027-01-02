use crate::{
    backend::{Event as BackendEvent, Failure},
    state::Shell,
};
use gpui::{Context, Window};
#[path = "events_backend.rs"]
mod backend;
#[path = "events_batch.rs"]
mod batch;
#[path = "events_effect.rs"]
mod effect;
#[path = "events_filesystem.rs"]
mod filesystem;
#[path = "events_ipc.rs"]
mod ipc;
#[path = "events_quit.rs"]
mod quit;
#[path = "events_routes.rs"]
mod routes;
#[path = "events_session.rs"]
mod session;
#[path = "events_slow.rs"]
mod slow;
use effect::Effect;
// Only the status tests read the sentence directly; the window reads it through slow_line.
#[cfg(test)]
pub(crate) use slow::slow_sentence;

impl Shell {
    pub(crate) fn receive(
        &mut self,
        side: usize,
        event: BackendEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let effect = self.receive_drawn(side, event, window, cx);
        self.settle_effect(side, effect, window, cx);
        self.cancel_covered_input(cx);
    }

    fn receive_one(
        &mut self,
        side: usize,
        event: BackendEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Effect {
        let (event, undo) = match event {
            BackendEvent::UndoRefused { refusal, progress } => (*refusal, progress),
            event => (event, Default::default()),
        };
        let Some((event, folder)) = self.routed_backend_event(side, event, window, cx) else {
            return Effect::Frame;
        };
        let (event, system) = self.filesystem_flags(side, event);
        let paths_reply = match &event {
            BackendEvent::Paths(_) => true,
            BackendEvent::Refused {
                operation, path, ..
            } => operation == "paths" || (operation == "stale" && path == "paths"),
            _ => false,
        };
        if paths_reply
            && self.panes[side]
                .as_mut()
                .is_some_and(|host| host.nav.consume_orphan_paths())
        {
            self.after_paths_release(side, window, cx);
            return Effect::Frame;
        }
        // PaneWire.qml onFailed: a dead backend with a rename out names the rename, in the state slot and the bar.
        let rename_out = matches!(event, BackendEvent::Failed(_))
            && self
                .rename
                .edit
                .as_ref()
                .is_some_and(|edit| edit.side == side && edit.pending.is_some());
        if self.git_event(side, &event, cx) || self.tags_event(side, &event, window, cx) {
            return Effect::Frame;
        }
        let renamed = self.rename_event(side, &event, window, cx);
        self.rename_sync_gate(window, cx);
        if renamed {
            return Effect::Frame;
        }
        let tab_settled = if let BackendEvent::Peeked(document) = &event {
            self.tab_peeked(side, document, window, cx)
        } else {
            false
        };
        if self.permissions_event(side, &event, window, cx) {
            return Effect::Frame;
        }
        if matches!(event, BackendEvent::Failed(_) | BackendEvent::Drained) {
            self.properties_stopped(side, cx);
            if self
                .menu
                .captured
                .as_ref()
                .is_some_and(|capture| capture.side == side)
            {
                self.retire_menu(window, cx);
            }
        }
        if let BackendEvent::Producer(line) = &event
            && self.listing_query_line(side, line, window, cx)
        {
            return Effect::Frame;
        }
        if let Some(effect) = self.route_surface_event(side, &event, window, cx) {
            return effect;
        }
        if let BackendEvent::Producer(line) = &event
            && self.search_line(side, line, window, cx)
        {
            return Effect::Frame;
        }
        if self.output_event(side, &event, cx) {
            return Effect::Frame;
        }
        if matches!(event, BackendEvent::Failed(_) | BackendEvent::Drained) {
            self.swap_dying(side, cx);
            self.search_leave_async(side, window, cx);
            self.search_landed(side, true, window, cx);
        }
        let event = match event {
            BackendEvent::Producer(line) | BackendEvent::Operations(line) => {
                return self.receive_producer(side, line, window, cx);
            }
            BackendEvent::Path(answer) => {
                // Only jumped replies use this variant; peeks keep the complete document below.
                let _stale_jump = self.path_answer(side, answer, window, cx);
                return Effect::Frame;
            }
            BackendEvent::Peeked(document) => {
                if let Some(answer) = crate::path::answer(&document)
                    && self.path_answer(side, answer, window, cx).is_none()
                {
                    return Effect::Frame;
                }
                // The protected unclaimed return retains the original complete Columns wire input.
                BackendEvent::Peeked(document)
            }
            event => event,
        };
        if let BackendEvent::Plugins(line) = &event {
            self.settings_plugins_reply(line, cx);
            return Effect::Frame;
        }
        if matches!(event, BackendEvent::Drained | BackendEvent::Failed(_)) {
            self.settings_plugins_failed(side, cx);
        }
        if let Some(drawn) = self.columns_event(side, &event, window, cx) {
            // A stored hidden answer changes nothing; one that also settled a dropped tab does.
            return if drawn || tab_settled {
                Effect::Frame
            } else {
                Effect::Silent
            };
        }
        if self.trash_event(side, &event, window, cx) {
            return Effect::Frame;
        }
        if matches!(event, BackendEvent::Failed(_) | BackendEvent::Drained)
            && let Some(host) = self.trash.as_ref().filter(|host| host.backend_side == side)
        {
            host.pane.update(cx, |pane, cx| pane.transport_failed(cx));
        }
        self.report_operation_failure(side, &event, undo, cx);
        let (event, fs_class) = self.filesystem_details(side, event, cx);
        let Some(host) = &mut self.panes[side] else {
            return Effect::Frame;
        };
        match host.refuse_jump(&event) {
            crate::input::jump::JumpRefusal::Retired => {
                self.finish_jump(side, cx);
                return Effect::Frame;
            }
            crate::input::jump::JumpRefusal::Active => {}
            crate::input::jump::JumpRefusal::None => {
                host.grid_refusal(&event);
            }
        }
        host.prune_jump();
        let before = host.pane.path().to_owned();
        match event {
            BackendEvent::Session { .. } | BackendEvent::ContentsRefresh { .. } => {
                self.route_search_session(side, event, window, cx);
                return Effect::Frame;
            }
            BackendEvent::Plugins(_) => unreachable!("plugins handled above"),
            BackendEvent::FilesystemDetails { .. } | BackendEvent::FilesystemSystem { .. } => {
                unreachable!("filesystem fanout handled above")
            }
            BackendEvent::Peeked(_) => unreachable!(),
            BackendEvent::TrashLine(_) => unreachable!(),
            BackendEvent::Path(_) => unreachable!(),
            BackendEvent::Producer(_) | BackendEvent::Operations(_) => {
                unreachable!("producer handled above")
            }
            BackendEvent::FolderListed { .. }
            | BackendEvent::Numbered { .. }
            | BackendEvent::UndoRefused { .. } => unreachable!(),
            BackendEvent::Garbled(_) => unreachable!("refused as parse above"),
            BackendEvent::ListDetails(reply) => {
                let changed = self.list_details(side, reply, cx);
                if changed == Some(true) {
                    self.settle_size_order(side, window, cx);
                }
                return changed.is_some().into();
            }
            BackendEvent::Filesystem(facts) => {
                let supported = self.can_tag(side);
                self.filesystem_answer(side, facts, fs_class, system, cx);
                if supported != self.can_tag(side) {
                    self.refresh_tag_capability(side, window, cx);
                }
                return Effect::Sheet;
            }
            BackendEvent::Drained => self.backend_drained(side, window, cx),
            BackendEvent::Failed(error) => {
                self.backend_failed(side, error, rename_out, window, cx);
            }
            BackendEvent::Refused {
                operation,
                path,
                message,
                mode,
            } => {
                if !self.backend_refused(side, operation, path, message, mode, undo, window, cx) {
                    return Effect::Frame;
                }
            }
            BackendEvent::ReloadChanged(changed) => {
                host.nav.reload_changed = Some(changed);
                return Effect::Sheet;
            }
            BackendEvent::Changed { path } => {
                let now = host.pane.now();
                host.nav.changed(&host.pane, &path, now);
                self.arm_watch(side, window, cx);
                // The re-read this owes paints when it lands; until then nothing on screen differs.
                return Effect::Sheet;
            }
            BackendEvent::Located(located) => {
                if self.retry_located(side, &located, window, cx) {
                    return Effect::Frame;
                }
                let tab_taken = self.tab_located(side, &located);
                let Some(host) = self.panes[side].as_mut() else {
                    return Effect::Frame;
                };
                let mut replacing = false;
                let cursor_before = host.pane.cursor;
                let taken = match located.id {
                    Some(id)
                        if host.nav.take_selected(
                            &mut host.pane,
                            &located.directory,
                            id,
                            located.ok,
                            &located.matches,
                            &mut host.selected,
                        ) =>
                    {
                        true
                    }
                    Some(id) => {
                        // Keep the Escape snapshot current while a replacement drag owns the live selection.
                        let band_marks = host.input.band.as_mut().map(|band| {
                            replacing = band.replacing();
                            (&mut band.before, &mut band.before_lone, replacing)
                        });
                        host.nav.take_located_many(
                            &mut host.pane,
                            &located,
                            id,
                            &mut host.selected,
                            band_marks,
                        )
                    }
                    None => host.nav.take_located(
                        &mut host.pane,
                        &located.directory,
                        &located.path,
                        located.index,
                    ),
                };
                if taken || tab_taken {
                    if let Some(band) = host.input.band.as_mut().filter(|_| taken) {
                        band.relocate_cursor(cursor_before, host.pane.cursor);
                    }
                    host.input.selection.sync(&host.selected);
                    if !replacing {
                        host.take_lone_mark();
                    }
                    let now = host.pane.now();
                    host.nav.settle(&host.pane, now);
                    self.land_line(side, window);
                    self.tab_landed(side, window, cx);
                    self.run_navigation(side, window, cx);
                    self.settle_size_order(side, window, cx);
                    self.rows_released(side, window, cx);
                }
                return (taken || tab_taken).into();
            }
            BackendEvent::Paths(paths) => {
                if host.nav.take_paths(&mut host.pane, &paths, &host.selected) {
                    self.after_paths_release(side, window, cx);
                    return Effect::Frame;
                }
                return Effect::Sheet;
            }
            BackendEvent::Reply(reply) => {
                let mut said = None;
                let failure = match &reply {
                    flea::protocol::Reply::Error {
                        operation,
                        message,
                        mode,
                        ..
                    } => Some((operation.clone(), message.clone(), *mode)),
                    _ => None,
                };
                // The rows of a re-read the watch asked for paint it; its count line alone changes nothing drawn.
                let silent = matches!(reply, flea::protocol::Reply::Listed { .. })
                    && host.pane.swap.watched();
                if matches!(reply, flea::protocol::Reply::Rows { .. }) {
                    host.nav.refresh_size_anchor(&host.pane, &host.selected);
                }
                let received = host
                    .pane
                    .receive_listing_reply(reply, folder, host.pane.now());
                host.prune_jump();
                if received.is_err() || (failure.is_some() && matches!(received, Ok(true))) {
                    host.cancel_pending_input();
                }
                if host.pane.swap.has_ready() || !host.pane.busy() {
                    host.garbled_wait = None;
                }
                match received {
                    Ok(true) => {
                        if let Some((operation, message, mode)) = failure {
                            said = Some((operation.clone(), message.clone()));
                            self.surfaces[side].refuse(crate::window::surfaces::Refusal {
                                operation,
                                message,
                                mode,
                            });
                            self.surfaces[side].filesystem.settle_without_facts();
                        }
                        host.changed(&self.locale);
                        Self::enter_filesystem(host, &mut self.surfaces[side].filesystem);
                        let name = self.locale.catalog.tr("places.row.recent");
                        self.path_labels[side] = super::recent::path_label(host, &name);
                        if host.answered {
                            self.deadlines[side] = None;
                        }
                        self.seam.rows(&host.pane);
                    }
                    Ok(false) => {
                        self.after_navigation(side, &before, window, cx);
                        self.arm_transition(side, window, cx);
                        return (!silent).into();
                    }
                    Err(message) => {
                        said = Some(("protocol".into(), String::new()));
                        if host.pane.fail("protocol", "", "", 0, host.pane.now()) {
                            self.surfaces[side].refuse(crate::window::surfaces::Refusal {
                                operation: "protocol".into(),
                                message: String::new(),
                                mode: 0,
                            });
                        }
                        host.changed(&self.locale);
                        host.record_error(
                            Failure {
                                key: "window.backend_protocol",
                                detail: self.locale.catalog.tr(&message),
                            },
                            &self.locale,
                        );
                    }
                }
                if let Some((operation, message)) = said {
                    self.status_refused(&operation, &message, "", cx);
                }
            }
        }
        self.opener_row_ready(side, window, cx);
        self.search_landed(side, false, window, cx);
        self.settle_dual(window, cx);
        self.after_navigation(side, &before, window, cx);
        self.arm_transition(side, window, cx);
        self.fileops_arrival(side, window, cx);
        self.ipc_listing_answered(side, window, cx);
        Effect::Frame
    }
}
