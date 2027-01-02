//! Captured menu choices and status publication retain their operation session owner.
use super::*;

impl Shell {
    pub(crate) fn fileops_new_file(
        &mut self,
        side: usize,
        chosen: Option<&crate::g2::context_menus::join::Chosen>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Recent is a history and has no folder for the new file.
        if self.recent_refuses(side, "menu.refusal.recent_new_file", cx) {
            if let Some(chosen) = chosen {
                chosen.claim();
            }
            return;
        }
        if self
            .panes
            .get(side)
            .and_then(Option::as_ref)
            .is_none_or(|host| host.backend.is_none())
        {
            return;
        }
        let Some(folder) = self.creation_folder(side, chosen, cx) else {
            return;
        };
        let Some(view) = self.operation_overlay(side, window, cx) else {
            return;
        };
        if chosen.is_some_and(|chosen| !chosen.claim()) {
            return;
        }
        let Some(id) = self.fileops_creation_requested(side, "newFile", &folder.path, cx) else {
            return;
        };
        view.update(cx, |overlay, cx| {
            overlay.new_file(id, &folder.path, cx);
            overlay.new_file_destination = folder.expected.map(|expected| (id, expected));
        });
        self.show_operation(&view, cx);
        self.flush_operations(side, cx);
    }

    pub(crate) fn observe_operations(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.operations.chosen_subscription.is_some() {
            return;
        }
        let entity = cx.entity();
        self.operations.chosen_subscription = Some(cx.subscribe_in(
            &entity,
            window,
            |shell, _, chosen: &crate::g2::context_menus::join::Chosen, window, cx| {
                if shell.archive_chosen(chosen, window, cx) {
                    return;
                }
                if chosen.action == "newFile" {
                    if chosen.captured.background {
                        shell.fileops_new_file(chosen.captured.side, Some(chosen), window, cx);
                    }
                    return;
                }
                let side = chosen.captured.side;
                if !matches!(chosen.action.as_str(), "copyTo" | "moveTo")
                    || !chosen.captured.ready
                    || chosen.captured.background
                    || chosen.paths.is_empty()
                    || shell
                        .panes
                        .get(side)
                        .and_then(Option::as_ref)
                        .is_none_or(|host| host.backend.is_none())
                {
                    return;
                }
                let Some(view) = shell.operation_overlay(side, window, cx) else {
                    return;
                };
                if !chosen.claim() {
                    return;
                }
                shell.operations.origins[side] = Some(chosen.clone());
                view.update(cx, |overlay, cx| {
                    overlay.model.held_listing = chosen.captured.listing as u64;
                    overlay.copy_to(
                        chosen.captured.id,
                        chosen.action == "moveTo",
                        &chosen.captured.path,
                        cx,
                    );
                });
                shell.show_operation(&view, cx);
                shell.flush_operations(side, cx);
            },
        ));
        self.operations.status_subscription = Some(cx.subscribe_in(
            &entity,
            window,
            |shell, _, update: &OperationUpdate, _, cx| {
                if let Some(said) = update.said.last() {
                    let catalog = shell.locale.catalog.clone();
                    shell.sync_footer_owner(cx);
                    shell.sync_card_cover(cx);
                    let footer = shell.footer(cx);
                    let (line, shown) = footer
                        .read_with(cx, |footer, _| (footer.line.clone(), footer.message_line()));
                    // The folder line keeps the receipt and its expiry for after Trash closes; a covering Trash line shows a copy.
                    let extra = (shown.entity_id() != line.entity_id()).then_some(shown);
                    for line in std::iter::once(line).chain(extra) {
                        line.update(cx, |line, cx| {
                            line.update(cx, |messages, now| {
                                if said.behind {
                                    messages.say_receipt_behind(&catalog, &said.text, now);
                                } else {
                                    messages.say_receipt(
                                        &catalog,
                                        &said.text,
                                        said.error,
                                        &said.detail,
                                        now,
                                    );
                                }
                            });
                        });
                    }
                }
            },
        ));
    }
}

pub(super) fn take_outbox(overlay: &mut Overlay) -> Vec<String> {
    let mut outbox = std::mem::take(&mut overlay.model.outbox);
    if let Some((id, expected)) = overlay.new_file_destination {
        for line in &mut outbox {
            if flea::json::field_str(line, "c").as_deref() == Some("newfile")
                && flea::json::field_usize(line, "id") == usize::try_from(id).ok()
                && line.ends_with('}')
            {
                line.pop();
                line.push_str(&Shell::creation_destination_fields(Some(expected)));
                line.push('}');
            }
        }
    }
    outbox
}

pub(super) fn disconnect(overlay: &mut Overlay, cx: &mut Context<Overlay>) {
    overlay.model.failed("backend", "");
    overlay.model.dialog = None;
    overlay.model.confirm = None;
    overlay.model.trash_held = None;
    overlay.model.menu_held = None;
    overlay.model.wire.transfer.running = false;
    overlay.model.wire.queued.clear();
    overlay.model.writing_jobs.clear();
    overlay.model.pending_transfer_job = None;
    overlay.model.transfer_cancelling = false;
    overlay.model.wire.held.clear();
    overlay.model.wire.held_since = None;
    overlay.model.emptying.running = false;
    overlay.model.sticky.clear();
    overlay.model.said.clear();
    overlay.model.said.push(super::super::model::Said {
        text: overlay.catalog.tr("window.backend_stopped"),
        error: true,
        detail: String::new(),
        behind: false,
    });
    overlay.model.outbox.clear();
    for job in &mut overlay.model.jobs.rows {
        job.undo = false;
        if flea::ui_logic_file_ops::jobs::unfinished(job) {
            job.state = "failed".into();
            job.reason = overlay.catalog.tr("window.backend_stopped");
        }
    }
    overlay.schedule(cx);
}
