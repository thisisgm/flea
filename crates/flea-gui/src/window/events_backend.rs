use crate::{
    backend::{Event as BackendEvent, Failure},
    state::Shell,
};
use gpui::{Context, Window};
use std::io::Write;

impl Shell {
    pub(super) fn backend_line(
        &mut self,
        side: usize,
        event: BackendEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<BackendEvent> {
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
        host.nav.after_failure(&mut host.pane, "backend");
        host.input.queued = None;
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        let current = path.is_empty() || path == host.pane.path() || path == host.pane.place();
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
        let ended = host
            .pane
            .fail(&operation, &path, &message, mode, host.pane.now());
        if ended {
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
        host.nav.after_failure(&mut host.pane, &operation);
        self.run_navigation(side, window, cx);
        if !ended {
            if !matches!(operation.as_str(), "scan" | "list" | "window") || current {
                self.status_refused(&operation, &message, &named, cx);
            }
            return;
        }
        if operation == "scan" {
            self.report_scan_error(side, &message, &named, cx);
        } else {
            self.status_refused(
                if operation == "parse-swap" {
                    "parse"
                } else {
                    &operation
                },
                &message,
                &named,
                cx,
            );
        }
    }
}
