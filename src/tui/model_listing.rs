use super::*;
use crate::tui;

impl Model {
    pub fn open(&mut self, path: PathBuf, wire: &mut Wire) -> io::Result<()> {
        if self.pending.is_some() {
            if path == self.path { self.relist.again(); }
            return Ok(());
        }
        if path == self.path {
            self.relist.sent();
        }
        // Cleared on send: a late re-sort reply belongs to the old listing, and a re-sort sent after this names its own anchor.
        tui::contents::navigate(self, wire)?;
        self.model3d.stop(wire)?;
        self.sort_anchor = None;
        if self.cancel_taildrop() {
            wire.send(vec![("c", word("menuaction")), ("op", word("close")), ("id", number(self.action_id))])?;
        }
        if path == self.path && self.navigation_before.is_none() {
            self.restore_cursor.get_or_insert(self.cursor);
            if self.restore_path.is_none() && self.menu_action != "deleteRestore" { self.restore_path = self.current_path(); }
        }
        self.parity17.copy_text = None;
        // A copy still resolving its rows ends with the listing it came from, so the older clipboard and its cut flag go too and the footer says so.
        if self.pending_clipboard && !self.discard_clipboard {
            self.discard_clipboard = true;
            self.clipboard.clear();
            self.cut = false;
            self.fail_key("clipboard.stale");
        }
        let same_folder = path == self.path
            && self.last_directory.as_ref() == Some(&self.path)
            && self.navigation_before.is_none()
            && self.prompts.trash.is_none()
            && self.search.is_empty();
        let before_target = if !same_folder {
            None
        } else if let Some(painted) = self.relist.input.painted_target() {
            painted
        } else if self.held || self.relist.input.is_active() || self.name_filter.waiting {
            self.relist.input.preserved_before_target()
        } else {
            tui::relist::target_snapshot(self)
        };
        self.relist.input.start_with(same_folder, before_target);
        if !same_folder {
            self.relist.input.clear_menu_target();
            self.relist.input.clear_missed_pointer_target();
        }
        self.pending = Some(path.clone());
        let result = wire.send(vec![
            ("c", word("list")),
            ("path", word(&path.exact_text())),
            ("first", number(self.height)),
            ("hidden", Json::Bool(self.hidden)),
            ("by", word(&self.sort)),
            ("foldersByName", Json::Bool(self.sort == "size")),
            ("desc", Json::Bool(self.reverse)),
            ("foldersFirst", Json::Bool(self.folders_first)),
            ("groupByKind", Json::Bool(self.group_by_kind)),
            ("keep", tui::actions::other_tabs(self)),
        ]);
        if result.is_err() {
            self.relist.input.start(false);
            self.pending = None;
            self.restore_navigation();
        }
        result
    }
    pub fn marks(&self) -> bool {
        !self.force_text_marks && (self.font_marks || self.capabilities.graphics == tui::capabilities::Protocol::Kitty)
    }
    pub fn row_size(&self, index: usize, row: &Row) -> String {
        if row.directory && self.folder_items && self.prompts.trash.is_none() {
            return self.folder_sizes.get(&index).map_or_else(String::new, |&(items, partial)| {
                format!("{}{}", if partial { ">" } else { "" }, tui::words::items(&self.i18n, items))
            });
        }
        let (bytes, partial) = self.folder_sizes.get(&index).copied().unwrap_or((row.size, row.directory));
        format!("{}{}", if partial { ">" } else { "" }, self.i18n.locale().format_size(bytes as u64))
    }
    pub(in crate::tui) fn resize_body(&mut self, cells: usize) {
        self.height = cells.max(1);
        tui::places::resize(self);
    }
    pub(in crate::tui) fn file_capacity(&self) -> usize {
        (self.height / tui::contents::row_height(self)).max(1)
    }
    pub(in crate::tui) fn search_count(&self, contents: bool) -> usize {
        (self.height / if contents { 2 } else { 1 }).clamp(1, 4096)
    }
    pub(in crate::tui) fn search_path(&mut self, path: PathBuf, wire: &mut Wire) -> io::Result<()> {
        if self.path == path { return Ok(()); }
        self.path = path;
        self.parents.clear();
        self.peek_sent = self.path.parent().map(flea::bytename::exact);
        if let Some(parent) = &self.peek_sent {
            wire.send(vec![("c", word("peek")), ("path", word(&parent.exact_text())),
                ("focus", word(&self.path.file_name().unwrap_or_default().exact_text())),
                ("first", number(self.height)), ("hidden", Json::Bool(self.hidden))])?;
        }
        Ok(())
    }
    pub(in crate::tui) fn search_settled(&mut self, wire: &mut Wire) -> io::Result<()> {
        if let Some(path) = &self.restore_path {
            wire.send(vec![("c", word("locate")), ("path", word(&path.exact_text()))])?;
        }
        self.locate_survivors(wire)
    }
    pub fn visible(&self) -> Vec<usize> {
        if self.filter.is_empty() { self.rows.range(self.top..self.top.saturating_add(self.file_capacity())).map(|(i, _)| *i).collect() }
        else { tui::filter::visible(self) }
    }
    pub fn restore_navigation(&mut self) {
        if let Some(before) = self.navigation_before.take() {
            self.back = before.back;
            self.forward = before.forward;
            self.tab = before.tab;
            if let Some(tabs) = before.tabs {
                self.tabs = tabs;
            }
        }
        self.restore_cursor = None;
        self.restore_path = None;
    }
    pub fn refresh(&mut self, wire: &mut Wire) -> io::Result<()> {
        if let Some(active) = &self.find.active {
            self.find.mode = active.contents;
            self.find.session.scope = active.scope;
            return tui::contents::start(
                self,
                self.search_query.clone(),
                self.search_from.clone().unwrap_or_else(|| self.path.clone()),
                wire,
            )
            .map(|_| ());
        }
        if !self.search.is_empty() && !self.search_query.is_empty() {
            self.searching = true;
            self.search = self.prompts.i18n.tr("find.starting");
            self.invalidate_rows();
            self.sort_anchor = None;
            wire.send(vec![("c", word("search")), ("path", word(&self.path.exact_text())),
                ("query", word(&self.search_query)), ("hidden", Json::Bool(self.hidden))])
        } else { self.open(self.path.clone(), wire) }
    }
    pub fn window(&mut self, wire: &mut Wire) -> io::Result<()> {
        if !self.filter.is_empty() { return tui::filter::window(self, wire); }
        if self.prompts.trash.is_some() { return tui::trashview::window(self, wire); }
        let old_top = self.top;
        let capacity = self.file_capacity();
        if self.cursor < self.top {
            self.top = self.cursor;
        }
        if self.cursor >= self.top + self.file_capacity() {
            self.top = self.cursor + 1 - capacity;
        }
        if self.top != old_top { self.scrolled_at = Some(std::time::Instant::now()); }
        wire.send(vec![
            ("c", word("window")),
            ("start", number(self.top)),
            ("count", number(capacity)),
        ])
    }
    pub fn row_path(&self, row: &Row) -> PathBuf {
        self.path.join(flea::bytename::text_path(&row.name))
    }
    // The displayed safe identity also feeds previews; actions separately refuse a held Find snapshot.
    pub fn current_path(&self) -> Option<PathBuf> {
        self.rows.get(&self.cursor).filter(|_| !tui::trashview::hides(self) && tui::contents::displayed_operable(self, self.cursor)).map(|row| self.row_path(row))
    }
    pub fn single_row(&self) -> Option<(usize, Row)> {
        match self.selected.len() {
            0 => self.rows.get(&self.cursor).cloned().map(|row| (self.cursor, row)),
            1 => {
                let index = *self.selected.first()?;
                self.target_row(index).map(|row| (index, row.into_owned()))
            }
            _ => None,
        }
    }
    pub fn next_rename(&mut self, wire: &mut Wire) -> io::Result<()> {
        let Some(batch) = self.bulk.take() else { return Ok(()); };
        if batch.send_next(wire, self.action_id)? {
            self.transfer_text(tui::words::args("tui.model.renaming", vec![tui::words::Text::Count(batch.completed + 1), tui::words::Text::Count(batch.total)]));
            self.menu_action = "bulkRename".into();
            self.bulk = Some(batch);
        } else {
            self.transfer.clear();
            self.menu_action.clear();
            self.say_text(if batch.completed == 0 { tui::words::Text::Key(if batch.cancelled { "tui.model.rename_cancelled" } else { "tui.model.no_names_changed" }) }
                else { tui::words::Text::Plural(if batch.cancelled { "tui.model.bulk_stopped" } else { "tui.model.bulk_done" }, batch.completed, vec![]) });
            self.restore_path = batch.last;
            wire.send(vec![("c", word("menuaction")), ("op", word("close")), ("id", number(self.action_id))])?;
            self.refresh(wire)?;
        }
        Ok(())
    }
    pub(super) fn locate_survivors(&mut self, wire: &mut Wire) -> io::Result<()> {
        if self.menu_action != "deleteRestore" { return Ok(()); }
        self.restore_id = self.restore_id.wrapping_add(1).max(1);
        wire.send(vec![("c", word("locate")), ("id", number(self.restore_id)), ("menuId", number(self.action_id)),
            ("paths", Json::Arr(self.restore_selection.iter().map(|path| word(&path.exact_text())).collect()))])
    }
    pub(super) fn restore_survivors(&mut self, value: &Json) -> bool {
        if self.menu_action != "deleteRestore" || self.pending.is_some() || self.searching
            || count(value, "id") != self.restore_id || text(value, "directory") != self.path.exact_text() { return false; }
        if flag(value, "ok") {
            for item in value.get("matches").and_then(Json::as_array).unwrap_or(&[]) {
                let path = flea::bytename::exact(text(item, "path"));
                let Some(index) = item.get("index").and_then(Json::as_f64).filter(|index| index.is_finite() && *index >= 0.0 && index.fract() == 0.0 && *index < self.total as f64) else { continue; };
                if !self.restore_selection.remove(&path) { continue; }
                self.selected.insert(index as usize);
                if let Some(row) = self.restore_marks.remove(&path) { self.selected_rows.insert(index as usize, row); }
            }
            if let Some(index) = self.selected.first() { self.cursor = *index; }
            self.relist.input.mark_bulk_selection(self.selected.is_empty());
            self.clear_key_arm();
        } else { self.fail_text(tui::words::args("tui.model.restore_deletion", vec![text(value, "error").into()])); }
        self.restore_selection.clear();
        self.restore_marks.clear();
        self.menu_action.clear();
        true
    }
    pub(super) fn refresh_deletion(&mut self, wire: &mut Wire) -> io::Result<()> {
        self.deletion = Some(Deletion::default());
        self.delete_marks.clear();
        self.menu_action = "deleteRefresh".into();
        wire.send(vec![("c", word("menuaction")), ("op", word("refreshDelete")), ("id", number(self.action_id))])
    }
    pub(super) fn cancel_taildrop(&mut self) -> bool {
        if self.taildrop_target.take().is_none() { return false; }
        self.menu_action.clear();
        self.menu = false;
        self.relist.input.clear_menu_target();
        self.message.clear();
        self.fail_key("tui.model.taildrop_cancelled_selection_changed");
        true
    }
    pub fn advance_taildrop(&mut self, wire: &mut Wire) -> io::Result<()> {
        if self.menu_action != "taildropRefresh" || self.taildrop.loading() { return Ok(()); }
        let current = self.taildrop_target.as_ref().and_then(|peer| self.taildrop.current_peer(peer));
        if current.is_none() || !self.taildrop.error.is_empty() {
            let reason = if self.taildrop.error.is_empty() { tui::words::Text::Key("tui.model.taildrop_device_is_unreachable") }
                else { tui::words::Text::Data(self.taildrop.error.clone()) };
            self.taildrop_target = None;
            self.menu_action.clear();
            self.message.clear();
            self.fail_text(reason);
            return wire.send(vec![("c", word("menuaction")), ("op", word("close")), ("id", number(self.action_id))]);
        }
        self.taildrop_target = current;
        self.menu_action = "taildrop".into();
        wire.send(vec![("c", word("menuaction")), ("op", word("validate")), ("id", number(self.action_id)), ("action", word("taildrop"))])
    }
    #[cfg(test)]
    pub fn say(&mut self, message: String) {
        self.words.clear_message();
        self.message = message;
        self.message_at = std::time::Instant::now();
    }
    pub fn shown(&self) -> Vec<usize> { tui::filter::shown(self) }
    pub fn filter_count(&self) -> usize { tui::filter::count_shown(self) }
    pub fn apply_filter(&mut self, query: String, wire: &mut Wire) -> io::Result<()> { tui::filter::change(self, query, wire) }
    pub fn indices(&self) -> Json {
        Json::Arr(if self.selected.is_empty() {
            vec![number(self.cursor)]
        } else {
            self.selected.iter().copied().map(number).collect()
        })
    }
    pub fn remember_selection(&mut self) {
        self.selected_rows.retain(|i, _| self.selected.contains(i));
        self.find.marks.retain(|i, _| self.selected.contains(i));
        self.remember_visible_selection();
    }
    pub(in crate::tui) fn clear_key_arm(&mut self) {
        self.key_arm.clear();
        self.trash_armed_at = None;
        self.key_arm_targets = None;
    }
    pub(in crate::tui) fn revalidate_key_arm(&mut self) {
        if self
            .key_arm_targets
            .as_ref()
            .is_some_and(|armed| !tui::relist::arm_still_valid(self, armed))
        {
            self.clear_key_arm();
        }
    }
    pub(in crate::tui) fn publish_rows(
        &mut self,
        keep: impl Fn(usize) -> bool,
        incoming: impl IntoIterator<Item = (usize, Row, Option<String>)>,
    ) {
        if !self.selected.is_empty() && self.relist.input.is_tracking_paint() {
            self.publish_checked_rows(keep, incoming);
        } else {
            self.rows.retain(|&i, _| keep(i));
            self.row_sources.retain(|&i, _| keep(i));
            for (index, row, source) in incoming {
                self.rows.insert(index, row);
                if let Some(source) = source {
                    self.row_sources.insert(index, source);
                } else {
                    self.row_sources.remove(&index);
                }
            }
        }
        self.rows_rev = self.rows_rev.wrapping_add(1);
        self.detail.invalidate();
        self.revalidate_key_arm();
    }
    pub fn invalidate_rows(&mut self) {
        self.parity17.follow = None;
        self.name_filter.reset();
        self.clear_key_arm();
        self.cancel_taildrop();
        self.rows.clear();
        self.row_sources.clear();
        self.rows_rev = self.rows_rev.wrapping_add(1);
        self.detail.invalidate();
        self.folder_sizes.clear();
        self.size_pending.clear();
        self.size_view.0.clear();
        self.selected.clear();
        self.selected_rows.clear();
        self.relist.input.clear_menu_target();
        self.relist.input.clear_marks_paint();
        self.find.marks.clear();
        self.preview_path.clear();
        self.retract_preview_errors(true);
        self.preview_reader.cancel();
        self.preview.clear();
        self.preview_body.clear();
        self.preview_metadata.clear();
        self.media_probe = None;
        self.preview_display.clear();
        self.preview_loaded = false;
        self.preview_generation = self.preview_generation.wrapping_add(1);
        self.preview_failed = None;
        self.preview_scroll = 0;
        self.image_file = None;
        self.thumb_index = None;
        self.player = None;
        self.pdf = None;
    }
    pub fn move_by(&mut self, delta: isize, extend: bool, wire: &mut Wire) -> io::Result<()> {
        if self.total == 0 || self.pending.is_some() {
            return Ok(());
        }
        let old = self.cursor;
        let old_painted = extend && self.relist.input.cursor_is_painted(self);
        if !self.filter.is_empty() {
            let shown = self.shown();
            if shown.is_empty() {
                return Ok(());
            }
            let index = shown.iter().position(|i| *i == self.cursor).unwrap_or(0);
            let next = (index as isize + delta)
                .max(0)
                .min(shown.len() as isize - 1) as usize;
            self.cursor = shown[next];
        } else {
            let next = self.cursor as isize + delta;
            self.cursor = if self.wrap {
                next.rem_euclid(self.total as isize) as usize
            } else {
                next.max(0).min(self.total as isize - 1) as usize
            };
        }
        if extend {
            self.selected.insert(old);
            self.mark_row(old, old_painted);
            self.selected.insert(self.cursor);
            self.mark_row(self.cursor, self.cursor == old && old_painted);
        }
        self.window(wire)
    }
    // True while this listing's parent peek is still unanswered.
    pub fn peek_out(&self) -> bool {
        matches!((&self.peek_sent, self.path.parent()), (Some(sent), Some(parent)) if sent.as_path() == parent)
    }
    pub fn active_operation(&self) -> usize {
        if self.job_status.id > 0 {
            self.job_status.id
        } else {
            self.transfer_id
        }
    }
}
