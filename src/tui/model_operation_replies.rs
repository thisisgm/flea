use super::*;
use crate::tui;

impl Model {
    pub(super) fn receive_operation(&mut self, value: Json, wire: &mut Wire) -> io::Result<()> {
        match text(&value, "t") {
            "transferstarted" => {
                self.progress_percent = None;
                self.transfer_id = count(&value, "id");
                self.transfer_total = count(&value, "n");
                self.transfer_moving = flag(&value, "moving");
                if self.job_status.id == 0 {
                    self.transfer_text(tui::words::args(if self.transfer_moving { "jobs.transfer.moving" } else { "jobs.transfer.copying" }, vec![tui::words::Text::Count(0), tui::words::Text::Count(self.transfer_total)]));
                }
            }
            "transferprogress" => {
                if self.job_status.id == 0 && count(&value, "id") == self.transfer_id {
                    let total = count(&value, "total");
                    self.progress_percent = (self.transfer_total > 0 && total > 0).then(|| {
                        let done = count(&value, "index") as u128 * total as u128 + count(&value, "bytes").min(total) as u128;
                        tui::jobstatus::ratio(done, total as u128 * self.transfer_total as u128)
                    });
                    self.transfer_text(tui::words::args(if self.transfer_moving { "jobs.transfer.moving" } else { "jobs.transfer.copying" }, vec![tui::words::Text::Count(count(&value, "index") + 1), tui::words::Text::Count(self.transfer_total)]));
                }
            }
            "transferitem" => {
                if !flag(&value, "ok") {
                    self.fail_text(tui::words::Text::Joined(vec![format!("{}: ", flea::bytename::display(text(&value, "name"))).into(), tui::words::Text::Cause(text(&value, "err").into())]));
                }
            }
            "renamed" if self.bulk.is_some() && self.menu_action == "bulkRename" => {
                let result = if flag(&value, "ok") { self.bulk.as_mut().unwrap().complete(text(&value, "path")) }
                    else { Err(tui::words::error("tui.model.bulk_rename_stopped_a_rename_could_not_finish")) };
                if let Err(error) = result {
                    self.fail_io(&error);
                    self.bulk.as_mut().unwrap().cancelled = true;
                }
                self.next_rename(wire)?;
            }
            "transferdone" | "trashed" | "undone" | "redone" | "renamed" | "made"
            | "duplicated" => {
                let operation = text(&value, "t");
                if operation == "transferdone" {
                    if count(&value, "id") != self.transfer_id {
                        return Ok(());
                    }
                    if self.job_status.id == 0 {
                        self.transfer.clear();
                    }
                    self.transfer_id = 0;
                    self.progress_percent = None;
                }
                if matches!(
                    operation,
                    "undone" | "redone" | "renamed" | "made" | "duplicated"
                ) && !flag(&value, "ok")
                {
                    if let Some(editor) = &mut self.editor {
                        editor.pending = false;
                    }
                    return Ok(());
                }
                let line = tui::prompts::receipt(self, &value);
                if !line.is_empty() { self.say_text(tui::prompts::receipt_text(self, &value)); }
                // A redo that landed and left something behind says so as an error, beside its receipt.
                let note = text(&value, "note");
                if operation == "redone" && !note.is_empty() { self.fail_text(tui::words::Text::Cause(note.into())); }
                if matches!(operation, "renamed" | "made" | "duplicated") {
                    self.restore_path = Some(flea::bytename::exact(text(&value, "path")));
                    self.editor = None;
                }
                self.refresh(wire)?;
            }
            "menuaction" if text(&value, "op") == "newFile" => {
                if count(&value, "id") != self.action_id || !self
                    .editor
                    .as_ref()
                    .is_some_and(|e| e.kind == "newfile" && e.pending)
                {
                    return Ok(());
                }
                if flag(&value, "ok") {
                    self.editor = None;
                    if !self.error.is_empty() { self.dismiss_error(); }
                    tui::prompts::record(self, "newfile", vec![flea::bytename::exact(text(&value, "path"))]);
                    self.say_text(tui::prompts::undoable_text(self, tui::words::Text::Key("receipt.fileCreated")));
                    self.restore_path = Some(flea::bytename::exact(text(&value, "path")));
                    self.refresh(wire)?;
                } else if let Some(editor) = &mut self.editor {
                    editor.pending = false;
                    editor.fail_data(text(&value, "error").into());
                }
            }
            "menuaction" if text(&value, "op") == "delete" && count(&value, "id") == self.action_id => {
                if !matches!(self.menu_action.as_str(), "deleteRunning" | "deleteCancelling") { return Ok(()); }
                if flag(&value, "stale") && self.menu_action == "deleteRunning" {
                    self.say_key("tui.model.selection_changed_confirm_again");
                    self.refresh_deletion(wire)?;
                    return Ok(());
                }
                self.menu_action.clear();
                self.deletion = None;
                if !flag(&value, "ok") {
                    if flag(&value, "cancelled") { self.say_key("tui.model.deletion_cancelled"); }
                    else { self.fail(text(&value, "error").into()); }
                } else if flag(&value, "stale") {
                    self.say_key("tui.model.deletion_cancelled");
                } else {
                    let mut line = vec![tui::words::Text::Plural("tui.model.deleted", self.menu_count, vec![tui::words::Text::Count(count(&value, "deleted"))])];
                    if flag(&value, "cancelled") { line.push(tui::words::Text::Key("tui.model.deleted_cancelled")); }
                    self.say_text(tui::words::Text::Joined(line));
                    if count(&value, "failed") > 0 { self.fail_text(tui::words::args("tui.model.deleted_failed", vec![tui::words::Text::Count(count(&value, "failed")), text(&value, "error").into()])); }
                    let remaining: BTreeSet<PathBuf> = value.get("remaining").and_then(Json::as_array).unwrap_or(&[]).iter().filter_map(Json::as_str).map(flea::bytename::exact).collect();
                    self.restore_marks = std::mem::take(&mut self.delete_marks);
                    self.restore_marks.retain(|path, _| remaining.contains(path));
                    self.restore_path = None;
                    self.restore_selection = remaining;
                    if !self.restore_selection.is_empty() { self.menu_action = "deleteRestore".into(); }
                    self.refresh(wire)?;
                }
                if self.menu_action != "deleteRestore" {
                    self.delete_marks.clear();
                    wire.send(vec![("c", word("menuaction")), ("op", word("close")), ("id", number(self.action_id))])?;
                }
            }
            "formats" | "actions" => tui::render::menu_run::receive(self, &value),
            "menuaction" if !self.menu_action.is_empty() && count(&value, "id") == self.action_id => {
                if tui::render::menu_run::reply(self, &value, wire)? {
                } else if !flag(&value, "ok") {
                    if !flag(&value, "cancelled") { self.fail(text(&value, "error").into()); }
                    self.menu_action.clear();
                    self.menu = false;
                    self.relist.input.clear_menu_target();
                    if self.taildrop_target.take().is_some() { self.message.clear(); }
                    self.deletion = None;
                    wire.send(vec![("c", word("menuaction")), ("op", word("close")), ("id", number(self.action_id))])?;
                } else if text(&value, "op") == "snapshot" && self.menu_action == "menu" {
                    tui::render::menu_run::ready(self, wire)?;
                } else if text(&value, "op") == "snapshot" && self.menu_action == "deleteSnapshot" {
                    self.menu_action = "deletePrepare".into();
                    wire.send(vec![("c", word("menuaction")), ("op", word("prepareDelete")), ("id", number(self.action_id))])?;
                } else if (text(&value, "op") == "prepareDelete" && self.menu_action == "deletePrepare")
                    || (text(&value, "op") == "refreshDelete" && self.menu_action == "deleteRefresh") {
                    let token = count(&value, "token");
                    if token == 0 { return Err(tui::words::error("tui.model.deletion_could_not_be_confirmed_try_again")); }
                    self.menu_count = count(&value, "count");
                    self.deletion = Some(Deletion { token, count: self.menu_count, destructive: false, scroll: 0 });
                    self.menu_action = "deleteConfirm".into();
                } else if text(&value, "op") == "snapshot" && self.menu_action == "bulkSnapshot" {
                    self.menu_action = "bulk".into();
                    wire.send(vec![("c", word("menuaction")), ("op", word("validate")), ("id", number(self.action_id)), ("action", word("bulk"))])?;
                } else if text(&value, "op") == "validate" && text(&value, "action") == self.menu_action {
                    let paths: Vec<String> = value.get("paths").and_then(Json::as_array).unwrap_or(&[]).iter().filter_map(Json::as_str).map(str::to_owned).collect();
                    let action = std::mem::take(&mut self.menu_action);
                    if action == "bulk" {
                        if paths.len() != self.menu_count {
                            self.fail_key("tui.model.bulk_rename_selection_is_incomplete_select_the_items_again");
                        } else {
                            match tui::batch::Batch::new(paths.into_iter().map(flea::bytename::exact).collect()) {
                                Ok(batch) => { self.bulk = Some(batch); self.menu_action = "bulkEditor".into(); }
                                Err(error) => self.fail_io(&error),
                            }
                        }
                        if self.menu_action != "bulkEditor" {
                            wire.send(vec![("c", word("menuaction")), ("op", word("close")), ("id", number(self.action_id))])?;
                        }
                    } else if action == "open" {
                        if !paths.iter().any(|path| flea::bytename::exact(path) == self.menu_path) {
                            self.fail_key("tui.model.could_not_open_selected_file");
                        } else if self.menu_directory {
                            if self.pending.is_some() { self.menu_action = "openWaiting".into(); }
                            else {
                                let path = self.menu_path.clone();
                                tui::actions::navigate(self, path, wire)?;
                            }
                        } else if let Err(error) = tui::launch::open(self, self.menu_path.clone()) {
                            self.fail_io(&error);
                        }
                    } else if action == "taildrop" {
                        self.message.clear();
                        if let Some(peer) = self.taildrop_target.take() {
                            if self.menu_count == 0 || paths.len() < self.menu_count {
                                self.fail_key("tui.model.taildrop_selection_is_incomplete");
                            } else {
                                match self.taildrop.send(&peer, &paths[..self.menu_count]) {
                                    Ok(()) => self.say_text(tui::words::args("tui.model.sending", vec![peer.label.clone().into()])),
                                    Err(error) => self.fail_io(&error),
                                }
                            }
                        }
                        wire.send(vec![("c", word("menuaction")), ("op", word("close")), ("id", number(self.action_id))])?;
                    }
                }
            }
            "menuaction" if self.sheet && self.properties.is_some() && count(&value, "id") == self.action_id => {
                if !flag(&value, "ok") {
                    self.properties = Some(vec![(String::new(), text(&value, "error").into())]);
                } else if text(&value, "op") == "snapshot" {
                    wire.send(vec![("c", word("menuaction")), ("op", word("properties")), ("id", number(self.action_id))])?;
                } else if text(&value, "op") == "properties" {
                    tui::render::cards::properties_reply(self, &value);
                }
            }
            "trashbrowse" => {
                tui::trashview::receive(self, &value);
                // The list brings the first rows, and the cursor may stand further down.
                if text(&value, "op") == "list" && self.prompts.trash.is_some() { tui::trashview::window(self, wire)?; }
            }
            "collisions" | "fatnames" => tui::prompts::collided(self, &value, wire)?,
            "error" => {
                let (kind, path, msg) = (text(&value, "where"), text(&value, "path"), text(&value, "msg"));
                // A journal error names the new path if the rename landed, or the lossy old path if the first look failed.
                let renaming = self.editor.as_ref().filter(|editor| editor.kind == "rename" && editor.pending && kind == "journal");
                let landed = renaming.map(|editor| editor.path.with_file_name(&editor.value)).filter(|to| *to == flea::bytename::exact(path));
                let stayed = landed.is_none() && renaming.is_some_and(|editor| flea::bytename::display(&editor.path.exact_text()) == flea::bytename::display(path));
                let held = self.editor.as_mut().filter(|editor| stayed || editor.kind == kind).map(|editor| { editor.pending = false; editor.fail_said(msg, &self.i18n); }).is_some();
                if !held {
                    match kind {
                        "scan" if msg == "permission denied" => self.fail_key("pane.locked"),
                        "scan" => self.fail(msg.into()),
                        _ => self.fail_text(tui::words::refused(kind, msg, &value)),
                    }
                }
                if landed.is_some() {
                    self.restore_path = landed;
                    self.editor = None;
                    self.refresh(wire)?;
                }
                tui::batch::refused(self, kind, path, wire)?;
                if kind == "scan" && self.pending.as_ref().is_some_and(|p| p.exact_text() == path) {
                    self.pending = None;
                    self.relist.input.start(false);
                    self.relist.landed(true);
                    self.restore_navigation();
                    if self.find.active.is_some() { self.refresh(wire)?; }
                }
                if self.menu_action == "deleteRestore" && matches!(text(&value, "where"), "scan" | "search") {
                    self.menu_action.clear();
                    self.restore_selection.clear();
                    self.restore_marks.clear();
                    wire.send(vec![("c", word("menuaction")), ("op", word("close")), ("id", number(self.action_id))])?;
                }
                if text(&value, "where") == "paths" {
                    self.pending_clipboard = false;
                    self.discard_clipboard = false;
                    self.choose_pending = false;
                    self.taildrop_target = None;
                }
            }
            _ => {}
        }
        Ok(())
    }
}
