//! Rail activation, editor and keyboard actions, dispatched by the window focus owner.
use super::*;
use flea::ui_logic_rail_places::rail::FavouriteError;

impl Producer {
    pub(super) fn retry_availability(&mut self, entry: &RailEntry, cx: &mut Context<Self>) {
        if let Some(index) = entry
            .favourite_index
            .filter(|_| matches!(entry.error, Some(FavouriteError::Status(_))))
        {
            if self.places.read(cx).favourites.inspecting {
                // The running check may predate this press; retry its error on the next painted frame.
                self.inspected_visible.clear();
                self.inspect_deferred = true;
                return;
            }
            self.places
                .update(cx, |places, cx| places.inspect(&[index], cx));
        }
    }

    pub fn activate(&mut self, index: usize, cx: &mut Context<Self>) {
        self.pending_hide_device = None;
        let Some(entry) = self.entry(index).filter(|entry| !entry.invalid_record()) else {
            return;
        };
        self.model.borrow_mut().heading_cursor = None;
        self.model.borrow_mut().cursor = Some(index);
        self.open_entry(entry, cx);
    }

    pub(super) fn open_entry(&mut self, entry: RailEntry, cx: &mut Context<Self>) {
        self.retry_availability(&entry, cx);
        if !entry.cannot_unlock {
            self.choose(entry.kind == Kind::Recent, cx);
        }
        match entry.kind {
            Kind::Recent => self.ask_recent(self.choice(), self.history_file(), cx),
            Kind::Trash => self.queue(Event::Trash),
            Kind::Share | Kind::Volume | Kind::Disk | Kind::Phone | Kind::Tag | Kind::PluginRow => {
                self.queue(Event::Activate(entry))
            }
            _ if !entry.path.starts_with('/') => self.queue(Event::Activate(entry)),
            _ if !entry.path.is_empty() => self.queue(Event::Open(entry.path.clone())),
            _ => {}
        }
        cx.notify();
    }

    /// Network shares, saved favorites, and sidebar tag rows use the same inline editor.
    pub fn start_rename(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        let Some(entry) = self.entry(index) else {
            return false;
        };
        if entry.error.is_some()
            || !(entry.group == Group::Network
                || entry.group == Group::Favourite && entry.favourite_index.is_some()
                || entry.group == Group::Tag && entry.tag.is_some())
        {
            return false;
        }
        let initial = if !entry.label.is_empty() || entry.label_key.is_empty() {
            entry.label.clone()
        } else {
            self.catalog.tr(entry.label_key)
        };
        let mut model = self.model.borrow_mut();
        model.cursor = Some(index);
        model.heading_cursor = None;
        model.reveal_cursor = true;
        model.renaming = Some(index);
        model.editor.begin(&initial);
        self.editor_dragging = false;
        drop(model);
        cx.notify();
        true
    }

    pub(crate) fn start_captured_tag_rename(&mut self, tag: &str, cx: &mut Context<Self>) -> bool {
        let row = self
            .sections
            .iter()
            .flat_map(|section| &section.rows)
            .position(|row| row.group == Group::Tag && row.tag == Some(tag));
        row.is_some_and(|row| self.start_rename(row, cx))
    }

    pub(crate) fn start_captured_favourite_rename(
        &mut self,
        index: usize,
        captured: &RailEntry,
        cx: &mut Context<Self>,
    ) -> bool {
        let row = self
            .sections
            .iter()
            .flat_map(|section| &section.rows)
            .position(|row| {
                row.group == Group::Favourite
                    && row.favourite_index == Some(index)
                    && row.path == captured.path
                    && row.original == captured.original
            });
        row.is_some_and(|row| self.start_rename(row, cx))
    }

    pub fn rename_push(&mut self, text: &str, cx: &mut Context<Self>) {
        let mut model = self.model.borrow_mut();
        if model.renaming.is_none() {
            return;
        }
        let text: String = text.chars().filter(|ch| !ch.is_control()).collect();
        model.editor.replace(None, &text);
        drop(model);
        cx.notify();
    }

    pub fn rename_backspace(&mut self, cx: &mut Context<Self>) {
        let mut model = self.model.borrow_mut();
        if model.renaming.is_none() {
            return;
        }
        model.editor.erase(false);
        drop(model);
        cx.notify();
    }

    /// Commits as a request to the owner of the saved place.
    pub fn commit_rename(&mut self, cx: &mut Context<Self>) {
        let model = self.model.borrow();
        let Some(index) = model.renaming else {
            return;
        };
        if model.editor.marked.is_some() {
            return;
        }
        let text = model.editor.text.as_str();
        let label = text.trim();
        let edit = self.entry(index).and_then(|entry| {
            if entry.group == Group::Tag {
                let clean = flea::ui_logic_rail_places::tagnames::sanitize_name(text);
                let default_label = entry
                    .tag
                    .map(|tag| {
                        self.catalog
                            .tr(flea::ui_logic_rail_places::tags::label_key(tag))
                    })
                    .unwrap_or_default();
                let target = if clean.is_empty() || clean == default_label {
                    String::new()
                } else {
                    clean
                };
                return (entry.label != target).then_some(Event::Rename {
                    entry,
                    label: target,
                });
            }
            (!label.is_empty() && entry.label != text && entry.label != label).then(|| {
                Event::Rename {
                    entry,
                    label: label.to_owned(),
                }
            })
        });
        drop(model);
        if let Some(edit) = edit {
            self.queue(edit);
        }
        self.cancel_rename(cx);
    }

    pub fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        self.editor_dragging = false;
        let cancelled = self.model.borrow_mut().renaming.take().is_some();
        if cancelled {
            self.model.borrow_mut().editor.close();
            cx.notify();
        }
    }

    pub(super) fn editor_press(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        if event.button != MouseButton::Left {
            return;
        }
        let mut model = self.model.borrow_mut();
        let rect = model
            .renaming
            .and_then(|index| self.laid.borrow().row(index)?.editor);
        let Some(rect) = rect else { return };
        let x = f32::from(event.position.x);
        let y = f32::from(event.position.y);
        if x < rect.x || x >= rect.x + rect.width || y < rect.y || y >= rect.y + rect.height {
            return;
        }
        let at = model.editor_index(x - rect.x - 4. + model.editor_scroll);
        match event.click_count {
            1 if event.modifiers.shift => model.editor.select_to(at),
            1 => model.editor.move_to(at),
            2 => {
                // A drawn hit can precede an edit; Entry bounds it to the current UTF-8 text.
                model.editor.move_to(at);
                let at = model.editor.cursor();
                let word = |ch: char| ch != '/' && !ch.is_whitespace();
                let text = &model.editor.text;
                let start = text[..at]
                    .char_indices()
                    .rfind(|(_, ch)| !word(*ch))
                    .map_or(0, |(at, ch)| at + ch.len_utf8());
                let end = text[at..]
                    .find(|ch: char| !word(ch))
                    .map_or(text.len(), |end| at + end);
                model.editor.move_to(start);
                model.editor.select_to(end);
            }
            _ => model.editor.select_all(),
        }
        self.editor_dragging = true;
        drop(model);
        cx.notify();
    }

    pub(super) fn editor_drag(&mut self, event: &gpui::MouseMoveEvent, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) || !self.editor_dragging {
            return;
        }
        let mut model = self.model.borrow_mut();
        let rect = model
            .renaming
            .and_then(|index| self.laid.borrow().row(index)?.editor);
        let Some(rect) = rect else { return };
        let at =
            model.editor_index(f32::from(event.position.x) - rect.x - 4. + model.editor_scroll);
        model.editor.select_to(at);
        drop(model);
        cx.stop_propagation();
        cx.notify();
    }

    pub fn rename_key(&mut self, event: &gpui::KeyDownEvent, cx: &mut Context<Self>) -> bool {
        use gpui::ClipboardItem;
        let stroke = &event.keystroke;
        let held = stroke.modifiers;
        let key = stroke.key.as_str();
        {
            let mut model = self.model.borrow_mut();
            if model.renaming.is_none() {
                return false;
            }
            if model.editor.ime_key(key) {
                cx.notify();
                return true;
            }
            if model.editor.marked.is_some() {
                return false;
            }
        }
        if key == "escape" {
            self.cancel_rename(cx);
            return true;
        }
        if key == "enter" {
            self.commit_rename(cx);
            return true;
        }
        let mut model = self.model.borrow_mut();
        let entry = &mut model.editor;
        match key {
            "backspace" | "delete" => entry.erase(key == "delete"),
            "left" | "right" | "home" | "end" => {
                let to = match key {
                    "left" if !held.shift && !entry.selected.is_empty() => entry.selected.start,
                    "right" if !held.shift && !entry.selected.is_empty() => entry.selected.end,
                    "left" => entry.previous(entry.cursor()),
                    "right" => entry.next(entry.cursor()),
                    "home" => 0,
                    _ => entry.text.len(),
                };
                if held.shift {
                    entry.select_to(to);
                } else {
                    entry.move_to(to);
                }
            }
            _ if crate::window::input::paste_key(event) => {
                if let Some(text) = crate::window::input::read_dialog_paste(cx) {
                    entry.replace(None, &text);
                }
            }
            "a" | "c" | "x" if (held.control || held.platform) && !held.alt => {
                if key == "a" {
                    entry.select_all();
                } else if let Some(text) = entry.copyable() {
                    cx.write_clipboard(
                        gpui::ClipboardKind::Standard,
                        ClipboardItem::new_string(text.to_owned()),
                    );
                    if key == "x" {
                        entry.replace(None, "");
                    }
                }
            }
            _ if stroke.key_char.is_some() && !held.control && !held.platform => return false,
            _ => {}
        }
        drop(model);
        cx.notify();
        true
    }

    pub fn key_action(&mut self, action: &str, cx: &mut Context<Self>) {
        self.pending_hide_device = None;
        // A row that is no longer drawn holds nothing.
        let cursor = self.cursor().filter(|index| *index < self.count());
        let index = cursor.unwrap_or(0);
        let last = self.count().saturating_sub(1);
        self.model.borrow_mut().pointer_focus = false;
        // A cursor key leaves the mark for the rows, even where the cursor cannot move.
        if action.starts_with("cursor") {
            if self.heading_step(action, cx) {
                return;
            }
            self.model.borrow_mut().heading_cursor = None;
            self.model.borrow_mut().mark_focused = false;
        }
        match action {
            "cursorDown" => {
                self.model.borrow_mut().cursor = Some(cursor.map_or(0, |i| (i + 1).min(last)))
            }
            "cursorUp" => self.model.borrow_mut().cursor = Some(index.saturating_sub(1)),
            "cursorFirst" => self.model.borrow_mut().cursor = Some(0),
            "cursorLast" => self.model.borrow_mut().cursor = Some(last),
            // Focus.js: l (pageForward) on the rail opens its row, as Enter does.
            "open" | "pageForward" if cursor.is_some() => self.activate(index, cx),
            "rename" if cursor.is_some() => {
                self.start_rename(index, cx);
            }
            "menu" if cursor.is_some() => match self.entry(index) {
                Some(entry) if entry.cannot_unlock => self.activate(index, cx),
                Some(entry) => self.queue(Event::Menu(entry)),
                None => {}
            },
            _ => {}
        }
        self.model.borrow_mut().reveal_cursor = true;
        cx.notify();
    }

    /// The unlock host lands the cursor on the unlocked row, as Sidebar.cursorIndex.
    pub fn set_cursor(&mut self, index: usize, cx: &mut Context<Self>) {
        self.pending_hide_device = None;
        self.model.borrow_mut().heading_cursor = None;
        self.model.borrow_mut().cursor = Some(index);
        cx.notify();
    }
}
