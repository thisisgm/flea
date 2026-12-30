use crate::{
    backend::{Event as BackendEvent, Failure},
    pane::swap::Displaced,
    state::Shell,
};
use flea::protocol::{FolderFacts, Reply, UndoProgress};
use gpui::{Context, Window};
use std::io::Write;

impl Shell {
    pub(super) fn routed_backend_event(
        &mut self,
        side: usize,
        event: BackendEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(BackendEvent, FolderFacts)> {
        if self.outline_undo_event(side, &event) {
            return None;
        }
        let event = match event {
            // A late answer to a request the pane has replaced can name the same path as the newest one.
            BackendEvent::Numbered { request, event } => {
                let host = self.panes[side].as_mut()?;
                if host.pane.list_requests != request {
                    return None;
                }
                if let Some(pending) = &host.pane.swap.pending
                    && pending.options.numbered
                    && let BackendEvent::Reply(Reply::Listed { path, .. })
                    | BackendEvent::FolderListed {
                        reply: Reply::Listed { path, .. },
                        ..
                    } = &*event
                    && (path.is_empty() || *path == pending.path)
                {
                    host.nav.accept_numbered_listing();
                }
                *event
            }
            event if self.unowned_listing_reply(side, &event) => return None,
            event => event,
        };
        let event = self.backend_line(side, event, window, cx)?;
        let (event, folder) = match event {
            BackendEvent::FolderListed { reply, folder } => {
                if let (Reply::Listed { path, .. }, Some(class)) = (&reply, &folder.class) {
                    self.listed_class(side, path, class);
                    crate::g2::plugins::emblems::record_folder_class(path, class, cx);
                }
                (BackendEvent::Reply(reply), folder)
            }
            event => (event, FolderFacts::default()),
        };
        Some((self.plugin_place_event(side, event)?, folder))
    }

    fn unowned_listing_reply(&self, side: usize, event: &BackendEvent) -> bool {
        let Some(host) = &self.panes[side] else {
            return false;
        };
        let pane = &host.pane;
        let Some(displaced) = pane.swap.displaced else {
            return false;
        };
        let Some(pending) = pane
            .swap
            .pending
            .as_ref()
            .filter(|pending| pending.options.numbered)
        else {
            return false;
        };
        match event {
            BackendEvent::Reply(Reply::Listed { .. }) | BackendEvent::FolderListed { .. } => {
                matches!(displaced, Displaced::Pair)
            }
            // The list's initial rows are numbered. Only a window asked for its ready listing is unnumbered.
            BackendEvent::Reply(Reply::Rows { start, listing, .. }) => !pending
                .ready
                .as_ref()
                .is_some_and(|held| pane.requests.answers(held, *start, *listing)),
            _ => false,
        }
    }

    pub(super) fn report_operation_failure(
        &mut self,
        side: usize,
        event: &BackendEvent,
        undo: UndoProgress,
        cx: &mut Context<Self>,
    ) {
        match event {
            BackendEvent::Drained | BackendEvent::Failed(_) => {
                self.fileops_reset(side);
                self.operation_failed(side, "backend", "", "", cx)
            }
            BackendEvent::Refused {
                operation,
                path,
                message,
                ..
            } => {
                // The footer publishes a refused Undo with its progress.
                let operation_message = if undo.retry || undo.completed > 0 {
                    ""
                } else {
                    message
                };
                self.operation_failed(side, operation, path, operation_message, cx);
            }
            _ => {}
        }
    }

    fn backend_line(
        &mut self,
        side: usize,
        event: BackendEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<BackendEvent> {
        // One unreadable line is logged and refused as v0.3.12's "parse" failure: the footer says it, a listing out still lands.
        match event {
            BackendEvent::Garbled(error) => {
                let diagnostic = self.locale.catalog.tr_args(error.key, &[&error.detail]);
                let _ = writeln!(std::io::stderr().lock(), "flea-gui: {diagnostic}");
                self.arm_garbled_wait(side, window, cx);
                if self.trash.as_ref().is_some_and(|host| {
                    host.backend_side == side && host.pane.read(cx).view().opened
                }) {
                    let text = flea::ui_logic_status_feedback::errors::sentence("parse", "", "")
                        .render(&self.locale.catalog);
                    self.trash_say(&text, true, cx);
                    return None;
                }
                Some(BackendEvent::Refused {
                    operation: "parse".into(),
                    path: String::new(),
                    message: "the backend sent a line this build cannot read".into(),
                    mode: 0,
                })
            }
            event => Some(event),
        }
    }

    fn arm_garbled_wait(&mut self, side: usize, window: &Window, cx: &mut Context<Self>) {
        let Some(host) = &mut self.panes[side] else {
            return;
        };
        let request = host.pane.list_requests;
        if !host.pane.busy()
            || host.pane.swap.has_ready()
            || host.stopped
            || host.error.is_some()
            || host
                .garbled_wait
                .as_ref()
                .is_some_and(|(id, _)| *id == request)
        {
            return;
        }
        let timer = cx
            .background_executor()
            .timer(std::time::Duration::from_millis(
                super::super::startup::LISTING_WAIT_MS,
            ));
        host.garbled_wait = Some((
            request,
            cx.spawn_in(window, async move |this, cx| {
                timer.await;
                let _ = this.update_in(cx, |shell, window, cx| {
                    let Some(host) = &mut shell.panes[side] else {
                        return;
                    };
                    host.garbled_wait = None;
                    if host.pane.list_requests == request
                        && host.pane.busy()
                        && !host.pane.swap.has_ready()
                        && !host.stopped
                        && host.error.is_none()
                    {
                        shell.receive(
                            side,
                            BackendEvent::Refused {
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

    pub(in crate::window) fn backend_failed(
        &mut self,
        side: usize,
        error: Failure,
        rename_out: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        // A backend that never listed leaves the path bar empty, as v0.3.12 writes the path only from an answer.
        let never_listed = host.pane.greatest_listing == 0;
        if host.pane.fail("backend", "", "", 0, host.pane.now()) {
            let refusal = crate::window::surfaces::Refusal {
                operation: "backend".into(),
                message: String::new(),
                mode: 0,
            };
            if rename_out {
                self.surfaces[side].refuse_saying(refusal, "jobs.rename.stopped");
            } else {
                self.surfaces[side].refuse(refusal);
            }
        }
        host.garbled_wait = None;
        self.deadlines[side] = None;
        host.nav.reset_paths();
        host.nav.after_failure(&mut host.pane, "backend");
        host.cancel_pending_input();
        host.changed(&self.locale);
        host.record_error(error, &self.locale);
        if never_listed {
            self.path_labels[side] = Default::default();
        }
        self.chrome.jumps[side] = 0;
        self.retire_status_owner(side, window, cx);
        if !rename_out {
            self.status_refused("backend", "", "", cx);
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn backend_refused(
        &mut self,
        side: usize,
        operation: String,
        path: String,
        message: String,
        mode: u32,
        undo: UndoProgress,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(host) = self.panes[side].as_mut() else {
            return false;
        };
        let current = path.is_empty() || path == host.pane.path() || path == host.pane.place();
        // A denied row of the shown listing is this folder, so the footer says the pane's own sentence too.
        let listed = crate::navigation::history::parent_of(&path) == host.path;
        let this_folder = path == host.path
            || (operation == "scan"
                && listed
                && flea::ui_logic_status_feedback::errors::denied(&operation, &message));
        let named = if this_folder {
            String::new()
        } else {
            crate::path::crumbs::failed_name(&path, &self.chrome.aliases)
        };
        // A delayed New Folder refusal reports the write without ending an in-flight listing.
        let ended = operation != "mkdir"
            && host
                .pane
                .fail(&operation, &path, &message, mode, host.pane.now());
        host.prune_jump();
        if ended {
            if matches!(
                host.pane.state.kind,
                crate::pane::Kind::Error | crate::pane::Kind::Locked
            ) {
                host.cancel_pending_input();
            }
            if !host.pane.busy() {
                host.garbled_wait = None;
                self.deadlines[side] = None;
            }
            self.surfaces[side].refuse(crate::window::surfaces::Refusal {
                operation: operation.clone(),
                message: message.clone(),
                mode,
            });
            host.changed(&self.locale);
        }
        if ended || (operation == "fsinfo" && current) {
            self.surfaces[side].filesystem.settle_without_facts();
        }
        let navigation_op = if operation == "stale" && path == "paths" {
            "paths"
        } else {
            &operation
        };
        if operation == "sort" && host.nav.has_size_sort() {
            host.sizes.size_sort_abandoned(false);
        }
        host.nav.after_failure(&mut host.pane, navigation_op);
        if navigation_op == "paths" {
            self.after_paths_release(side, window, cx);
        } else {
            self.run_navigation(side, window, cx);
            if operation == "sort" {
                self.replay_queued(side, window, cx);
                self.settle_size_order(side, window, cx);
            }
        }
        if !ended {
            if !matches!(operation.as_str(), "scan" | "list" | "window") || current {
                self.status_refused_with_undo(&operation, &message, &named, undo, cx);
            }
            // No landing follows a refused sort or locate, so a view switch that waited for it goes now.
            self.settle_outline_mode(side, window, cx);
            return false;
        }
        if operation == "scan" {
            self.report_scan_error(side, &message, &named, cx);
        } else {
            self.status_refused_with_undo(
                if operation == "parse-swap" {
                    "parse"
                } else {
                    &operation
                },
                &message,
                &named,
                undo,
                cx,
            );
        }
        ended
    }
}
