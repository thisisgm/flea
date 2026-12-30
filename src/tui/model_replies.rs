use super::*;
use crate::tui;

impl Model {
    pub fn receive(&mut self, value: Json, wire: &mut Wire) -> io::Result<()> {
        let replied = self.receive_reply(value, wire);
        // Any reply that empties the listing (a re-list, a search with no results) stops drawing the preview as focused.
        tui::layout::release_preview_focus(self);
        replied.and_then(|()| tui::fuzzy_jump::settle(self, wire))?;
        tui::editor_input::enter_once::landed(self, wire)
    }
    fn receive_reply(&mut self, value: Json, wire: &mut Wire) -> io::Result<()> {
        if tui::claims::receive(self, &value, wire)? { return Ok(()); }
        match text(&value, "t") {
            "jobs" | "job" => tui::jobstatus::receive(self, &value),
            "code" => tui::syntax::receive(self, &value),
            "model3d" => tui::model3d::receive(self, &value),
            "officepdf" => tui::office::receive(self, &value, wire)?,
            "filtered" => tui::filter::receive(self, &value, wire)?,
            "jumped" => tui::jump::receive(self, &value, wire)?,
            "fuzzyjumped" => tui::fuzzy_jump::receive(self, &value, wire)?,
            "listed" => {
                wire.listing = value.get("listing").map(|_| count(&value, "listing"));
                let mut same_folder = true;
                if let Some(path) = self.pending.take() {
                    let tab_change = self
                        .navigation_before
                        .as_ref()
                        .is_some_and(|before| before.tab_change);
                    self.empty_at = std::time::Instant::now();
                    let same_path = path == self.path;
                    self.path = path;
                    self.relist.landed(same_path && !tab_change);
                    let same = self.prompts.trash.take().is_none() && same_path && !tab_change;
                    same_folder = same;
                    self.last_directory = Some(self.path.clone());
                    self.cursor = self.restore_cursor.take().unwrap_or(0);
                    self.top = if same { self.top } else { self.cursor };
                    self.search.clear();
                    self.search_query.clear();
                    self.searching = false;
                    self.search_from = None;
                    if !same {
                        self.relist.input.start(false);
                        self.filter.clear();
                        if self.editor.as_ref().is_some_and(|editor| editor.kind == "filter") {
                            self.editor = None;
                        }
                    }
                    self.tabs[self.tab].path = self.path.clone();
                    self.navigation_before = None;
                }
                if self.total > 0 && count(&value, "n") == 0 { self.empty_at = std::time::Instant::now(); }
                self.total = count(&value, "n");
                self.invalidate_rows();
                self.cursor = self.cursor.min(self.total.saturating_sub(1));
                // Only the anchor still waited for moves the cursor; a superseded or foreign reply leaves the wait alive.
                if value.get("anchor").and_then(Json::as_str).is_some()
                    && text(&value, "path") == self.path.exact_text()
                    && self.sort_anchor.as_ref().is_some_and(|waiting| waiting.exact_text() == text(&value, "anchor"))
                {
                    let index = value.get("anchorIndex").and_then(Json::as_f64).unwrap_or(-1.0);
                    if index >= 0.0 && index.fract() == 0.0 && index < self.total as f64 {
                        self.cursor = index as usize;
                    } else {
                        // -1: the row is gone or hidden, so the anchor is spent and the clamped cursor stands.
                        self.sort_anchor = None;
                    }
                }
                // No parent column at /: clear it and send no peek, so nothing waits.
                match self.path.parent().map(flea::bytename::exact) {
                    None => {
                        self.parents.clear();
                        self.peek_sent = None;
                    }
                    Some(parent) => {
                        wire.send(vec![
                            ("c", word("peek")),
                            ("path", word(&parent.exact_text())),
                            ("focus", word(&self.path.file_name().unwrap_or_default().exact_text())),
                            ("first", number(self.height)),
                            ("hidden", Json::Bool(self.hidden)),
                        ])?;
                        self.peek_sent = Some(parent);
                    }
                }
                self.fs_requested = None;
                self.window(wire)?;
                if let Some(path) = self.restore_path.as_ref().filter(|_| !self.searching) {
                    self.relist.input.set_locate_pending(true);
                    wire.send(vec![
                        ("c", word("locate")),
                        ("path", word(&path.exact_text())),
                    ])?;
                }
                if !self.searching { self.locate_survivors(wire)?; }
                tui::fuzzy_jump::listed(self, same_folder, wire)?;
            }
            "located" if value.get("matches").is_some() => {
                if self.restore_survivors(&value) {
                    self.window(wire)?;
                    wire.send(vec![("c", word("menuaction")), ("op", word("close")), ("id", number(self.action_id))])?;
                }
            }
            "located" => {
                if self.pending.is_none()
                    && text(&value, "directory") == self.path.exact_text()
                    && self
                        .restore_path
                        .as_ref()
                        .is_some_and(|p| p.exact_text() == text(&value, "path"))
                {
                    let index = value.get("index").and_then(Json::as_f64).unwrap_or(-1.0);
                    if index >= 0.0 && index < self.total as f64 {
                        let index = index as usize;
                        let filter_state = tui::filter::answered(self).map(|matches| {
                            (
                                matches.binary_search(&index).is_ok(),
                                matches.binary_search(&self.cursor).is_ok(),
                                matches.first().copied(),
                            )
                        });
                        if let Some((in_filter, cursor_in_filter, first_match)) = filter_state {
                            let before_cursor = self.cursor;
                            if in_filter {
                                self.cursor = index;
                                if let Some(path) = &self.restore_path
                                    && self.rows.get(&index).is_some_and(|r| self.row_path(r) == *path)
                                {
                                    self.restore_path = None;
                                }
                            } else {
                                self.restore_path = None;
                                if !cursor_in_filter {
                                    self.cursor = first_match.unwrap_or(self.top);
                                }
                            }
                            if self.cursor != before_cursor {
                                self.clear_key_arm();
                            }
                            self.window(wire)?;
                        } else {
                            if self.cursor != index {
                                self.clear_key_arm();
                            }
                            self.cursor = index;
                            if !self.filter.is_empty() {
                                self.name_filter.located_restore = Some(index);
                            }
                            self.window(wire)?;
                        }
                    } else {
                        self.name_filter.located_restore = None;
                        if !self.search.is_empty() {
                            if let Some(parent) = self.restore_path.as_ref().and_then(|path| path.parent()).map(flea::bytename::exact) {
                                self.open(parent, wire)?;
                            } else { self.restore_path = None; }
                        } else { self.restore_path = None; }
                    }
                }
            }
            "rows" if self.prompts.trash.is_none() => {
                let empty = Vec::new();
                let kinds = value
                    .get("kinds")
                    .and_then(Json::as_array)
                    .unwrap_or(&empty);
                let rows = value.get("rows").and_then(Json::as_array).unwrap_or(&empty);
                let start = count(&value, "start");
                // An answered filter keeps the drawn matches other windows brought, and only those.
                let drawn = tui::filter::answered(self).map(|_| self.visible());
                let kept = |i: &usize| drawn.as_ref().is_some_and(|drawn| drawn.contains(i));
                self.rows.retain(|i, _| kept(i));
                self.row_sources.retain(|i, _| kept(i));
                self.detail.invalidate();
                for (i, row) in rows.iter().enumerate() {
                    if drawn.is_none() || kept(&(start + i)) {
                        self.rows.insert(start + i, Row::parse(row, kinds));
                        let source = text(row, "source");
                        if source.is_empty() {
                            self.row_sources.remove(&(start + i));
                        } else {
                            self.row_sources.insert(start + i, source.into());
                        }
                    }
                }
                self.rows_rev = self.rows_rev.wrapping_add(1);
                tui::preview::words::refresh_head(self);
                self.remember_selection();
                if let Some(path) = &self.restore_path
                    && let Some((&i, _)) = self.rows.iter().find(|(_, r)| self.row_path(r) == *path)
                    {
                        if self.cursor != i {
                            self.clear_key_arm();
                        }
                        self.cursor = i;
                        self.restore_path = None;
                        if self.cursor < self.top || self.cursor >= self.top + self.file_capacity() {
                            self.window(wire)?;
                        }
                    }
                if self
                    .key_arm_targets
                    .as_ref()
                    .is_some_and(|armed| !tui::relist::arm_still_valid(self, armed))
                {
                    self.clear_key_arm();
                }
            }
            "fsinfo" if self.pending.is_none() && text(&value, "path") == self.path.exact_text() => {
                self.disk_path = self.path.clone();
                self.disk_fs = text(&value, "fs").into();
                self.disk_free = count(&value, "free");
                self.disk_class = text(&value, "class").into();
            }
            "dirsized" if self.pending.is_none() => {
                let row = count(&value, "row");
                let field = if self.folder_items { "items" } else { "bytes" };
                if value.get(field).is_some() && self.size_pending.remove(&row) && self.rows.get(&row).is_some_and(|entry| entry.directory) {
                    self.folder_sizes.insert(row, (count(&value, field), flag(&value, "partial")));
                }
            }
            "thumbed" => {
                if self.thumb_index == Some(count(&value, "row"))
                    && !text(&value, "file").is_empty()
                {
                    self.image_file = Some(flea::bytename::exact(text(&value, "file")));
                }
            }
            "owner" => self.detail.receive(&value, &self.rows),
            "meta" => {
                if self.pending.is_none()
                    && count(&value, "row") == self.cursor
                    && count(&value, "token") == self.preview_requested
                    && self.current_path().as_ref() == Some(&self.preview_path)
                {
                    self.media_probe = Some((count(&value, "w"), count(&value, "h"), count(&value, "ms")));
                    tui::pane_state::meta(self, &value);
                    self.preview_width = 0;
                }
            }
            "peeked" => {
                if self
                    .preview_children
                    .as_ref()
                    .is_some_and(|path| path.exact_text() == text(&value, "path"))
                    && self.current_path().as_ref() == self.preview_children.as_ref()
                {
                    self.preview_rows_generation = self.preview_generation;
                    self.preview_rows = value.get("rows").and_then(Json::as_array).unwrap_or(&[]).iter().take(self.height).map(|row| Row::parse(row, &[])).collect();
                    tui::preview::peeked(self, &value);
                    self.preview.truncate(2);
                    if flag(&value, "failed") {
                        let key = self.preview_state.refusal.unwrap_or("pane.unread");
                        tui::preview::set_text(self, tui::words::Text::Key(key));
                    } else {
                        for row in value.get("rows").and_then(Json::as_array).unwrap_or(&[]) {
                            self.preview.push(format!(
                                "{} {}",
                                if flag(row, "d") { "›" } else { "□" },
                                flea::bytename::display(text(row, "n"))
                            ));
                        }
                        if count(&value, "n") == 0 && self.preview_rows.is_empty() {
                            tui::preview::set_text(self, tui::words::Text::Key("tui.model.empty_folder"));
                        }
                    }
                    self.preview_width = 0;
                    self.preview_children = None;
                    return Ok(());
                }
                if self
                    .path
                    .parent()
                    .map(|p| p.exact_text() == text(&value, "path"))
                    .unwrap_or(false)
                {
                    self.peek_sent = None;
                    self.parents = value
                        .get("rows")
                        .and_then(Json::as_array)
                        .unwrap_or(&[])
                        .iter()
                        .map(|r| Row::parse(r, &[]))
                        .collect();
                }
            }
            "changed" | "watchoverflow" => {
                if self.deletion.is_some() && self.menu_action == "deleteConfirm" {
                    self.refresh_deletion(wire)?;
                }
                if text(&value, "path") == self.path.exact_text() { self.folder_changed(wire)?; }
            }
            "paths" => {
                let choosing = self.choose_pending;
                if std::mem::take(&mut self.discard_clipboard) {
                    self.pending_clipboard = false;
                    return Ok(());
                }
                let paths: Vec<String> = value
                    .get("paths")
                    .and_then(Json::as_array)
                    .unwrap_or(&[])
                    .iter()
                    .filter_map(Json::as_str)
                    .map(str::to_owned)
                    .collect();
                if self.choose_pending {
                    self.choose_pending = false;
                    if paths.len() != self.choose_count || paths.iter().any(|p| !std::path::Path::new(p).is_absolute() || p.contains(['\n', '\r']) || flea::bytename::is_refused(p)) {
                        self.fail_key("tui.model.the_selection_changed_or_cannot_be_written_one_path_per_line_choose_it");
                    } else {
                        self.chosen = Some(paths.clone());
                        self.quit = true;
                    }
                }
                if self.pending_clipboard && !choosing {
                    self.pending_clipboard = false;
                    self.clipboard = paths;
                    self.say_text(tui::prompts::clipboard_text(self));
                }
            }
            "searching" | "searched" => {
                if self.search.is_empty() || self.pending.is_some() {
                    return Ok(());
                }
                self.total = count(&value, "n");
                self.searching = text(&value, "t") == "searching";
                self.search_scanned = count(&value, "scanned");
                self.search = tui::prompts::found(self, self.search_scanned);
                if !self.searching {
                    // Ranking changes every index; no action may use the discovery-order window.
                    self.invalidate_rows();
                    self.cursor = 0;
                    self.top = 0;
                    if let Some(path) = &self.restore_path {
                        wire.send(vec![("c", word("locate")), ("path", word(&path.exact_text()))])?;
                    }
                    self.locate_survivors(wire)?;
                }
                self.cursor = self.cursor.min(self.total.saturating_sub(1));
                self.window(wire)?;
            }
            _ => return self.receive_operation(value, wire),
        }
        Ok(())
    }
}
