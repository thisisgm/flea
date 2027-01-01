//! Background source loading and complete snapshot adoption for the live rail.
use super::*;
use flea::ui_logic_rail_places::order::with_statuses;

pub(crate) fn dirs_text(home: &str) -> String {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(home).join(".config"));
    std::fs::read_to_string(config.join("user-dirs.dirs")).unwrap_or_default()
}

impl Producer {
    pub fn set_locale(&mut self, catalog: Arc<I18n>, cx: &mut Context<Self>) {
        self.catalog = Arc::clone(&catalog);
        self.places.update(cx, |places, _| places.catalog = catalog);
        // A plugin title that now reads as a built-in heading moves under PLUGINS.
        self.rebuild(cx);
        self.provider.relabel(&self.catalog);
        self.model.borrow_mut().sections = Rc::new(self.provider.drawn.clone());
        cx.notify();
    }

    pub(super) fn load(&mut self, cx: &mut Context<Self>) {
        if self.polling {
            self.load_places(cx);
        }
    }

    pub(crate) fn load_places(&mut self, cx: &mut Context<Self>) {
        if self.loaded || self.loading {
            return;
        }
        self.loading = true;
        self.directory_reads += 1;
        let home = self.home.clone();
        let read = cx
            .background_executor()
            .spawn(async move { dirs_text(&home) });
        cx.spawn(async move |this, cx| {
            let dirs = read.await;
            let _ = this.update(cx, |producer, cx| {
                producer.dirs = dirs;
                producer.loaded = true;
                producer.loading = false;
                producer.rebuild(cx);
            });
        })
        .detach();
    }

    pub(super) fn rebuild(&mut self, cx: &mut Context<Self>) {
        if !self.loaded || self.state == Json::Null {
            return;
        }
        let saved = saved_places(&self.state);
        let in_use = self.places.read(cx).tags_in_use;
        let rows = home_entries(&self.home, &self.dirs, home_glyph);
        let records = &self.places.read(cx).favourites.records;
        let statuses = &self.places.read(cx).favourites.statuses;
        let favourites = with_statuses(stored_entries(records, &self.home), statuses);
        let places = self.state.get("places");
        let shown = |key| {
            places
                .and_then(|places| places.get(key))
                .and_then(Json::as_bool)
                != Some(false)
        };
        let mut sections = rail_sections(
            &rows,
            saved.shown,
            favourites,
            &in_use,
            self.tail
                .iter()
                .filter_map(|section| {
                    if section.heading.is_network() && !shown("showNetwork") {
                        return None;
                    }
                    let mut section = section.clone();
                    section.rows.retain(|row| {
                        let key = match row.group {
                            Group::Device => "showDevices",
                            Group::Network => "showNetwork",
                            _ => return true,
                        };
                        shown(key)
                    });
                    section.has_content().then_some(section)
                })
                .collect(),
            &[],
        );
        let custom = flea::ui_logic_rail_places::tagnames::custom_names(&self.state);
        flea::ui_logic_rail_places::tagnames::apply_to_sections(&mut sections, &custom);
        let catalog = Arc::clone(&self.catalog);
        self.replace_sections(
            flea::ui_logic_rail_places::plugin::plugin_headings(sections, |heading| {
                crate::g2::rail_places::content::heading_text(&catalog, heading).to_string()
            }),
            cx,
        );
    }

    /// Inspect only painted favorites, once per visible record set; failed reads retry on the next viewport change.
    pub(crate) fn inspect_visible(&mut self, cx: &mut Context<Self>) {
        if !self.polling {
            return;
        }
        let entries = self.entries();
        let visible: Vec<_> = self
            .laid
            .borrow()
            .rows
            .iter()
            .filter_map(|row| entries.get(row.index)?.favourite_index)
            .filter_map(|index| {
                self.places
                    .read(cx)
                    .favourites
                    .records
                    .get(index)
                    .map(|record| (index, record.clone()))
            })
            .collect();
        if visible != self.inspected_visible {
            // A viewport change during an inspect must still permit its next read after timeout.
            if self.places.read(cx).favourites.inspecting {
                self.inspected_visible.clear();
                self.inspect_deferred = !visible.is_empty();
                return;
            }
            let indices: Vec<_> = visible.iter().map(|(index, _)| *index).collect();
            self.inspected_visible = visible;
            self.inspect_deferred = false;
            self.places
                .update(cx, |places, cx| places.inspect(&indices, cx));
        }
    }

    /// U19 and U20 publish complete device and network sections through this seam.
    pub fn set_tail(&mut self, sections: Vec<RailSection>, cx: &mut Context<Self>) {
        self.tail = sections;
        self.rebuild(cx);
    }

    /// A committed listing adds only the tags it actually carries; the rail keeps their session union.
    pub fn tags_seen(&mut self, seen: &[bool; 7], cx: &mut Context<Self>) {
        if !seen
            .iter()
            .zip(self.places.read(cx).tags_in_use)
            .any(|(seen, used)| *seen && !used)
        {
            return;
        }
        self.places.update(cx, |places, cx| {
            for (used, seen) in places.tags_in_use.iter_mut().zip(seen) {
                *used |= *seen;
            }
            cx.notify();
        });
        self.rebuild(cx);
    }

    #[cfg(test)]
    pub(crate) fn fixture_home(&mut self, home: &str, dirs: &str, cx: &mut Context<Self>) {
        self.home = home.to_owned();
        self.dirs = dirs.to_owned();
        self.loaded = true;
        self.rebuild(cx);
    }

    /// The desktop's recent-files history, named from the environment the way the Recent row reads it.
    pub fn history_file(&self) -> String {
        flea::ui_logic_rail_places::recent::history_path(
            &std::env::var("XDG_DATA_HOME").unwrap_or_default(),
            &self.home,
        )
    }

    /// A re-read is no choice of the user's and moves no keyboard, but it still answers a choice waiting on its side.
    pub fn read_recent(&mut self, path: String, cx: &mut Context<Self>) {
        let waiting = self
            .recent_pending
            .as_ref()
            .filter(|ticket| ticket.side == self.side && !self.superseded(ticket));
        let choice = waiting.map_or_else(
            || Choice {
                keyboard: false,
                ..self.choice()
            },
            |ticket| ticket.choice,
        );
        self.ask_recent(choice, path, cx);
    }

    pub(super) fn ask_recent(&mut self, choice: Choice, path: String, cx: &mut Context<Self>) {
        // Places accepts only its newest read; a new ask cancels the older pending ticket.
        let mut ticket = self.request(Event::Recent(Vec::new()));
        ticket.choice = choice;
        self.recent_pending = Some(ticket);
        self.history_seen = self.places.read(cx).history_reads;
        self.places
            .update(cx, |places, cx| places.reread_history(path, cx));
    }

    pub fn replace_sections(&mut self, mut sections: Vec<RailSection>, cx: &mut Context<Self>) {
        // Always take the newest contents, including refreshes while folded.
        let hidden = self.folded.hide(&mut sections);
        self.publish_sections(sections, hidden, cx);
    }

    pub(super) fn publish_sections(
        &mut self,
        sections: Vec<RailSection>,
        hidden: super::disclosure::Hidden,
        cx: &mut Context<Self>,
    ) {
        let held = self.model.borrow().heading_cursor;
        if sections == self.sections {
            // Headings, the Command Palette and tab marks read folded rows too.
            if hidden != self.folded.hidden {
                self.folded.hidden = hidden;
                self.settle_heading(held);
                cx.notify();
            }
            return;
        }
        self.cancel_rename(cx);
        let after = flat(&sections);
        let before = self.entries();
        let remap = |index| {
            flea::ui_logic_rail_places::placeview::rail_cursor_after(&before, &after, index)
                .filter(|index| *index < after.len())
        };
        let old_cursor = self.cursor();
        let mut cursor = remap(old_cursor);
        let mut hide_reveal = false;
        if let Some(hidden_dev) = self.pending_hide_device.clone() {
            let still_present = after
                .iter()
                .any(|e| e.group == Group::Device && e.device == hidden_dev);
            if !still_present {
                self.pending_hide_device = None;
                if cursor.is_none()
                    && let Some(old_index) = old_cursor
                    && before
                        .get(old_index)
                        .is_some_and(|e| e.group == Group::Device && e.device == hidden_dev)
                    && !after.is_empty()
                {
                    let next_sibling = after
                        .get(old_index)
                        .is_some_and(|e| e.group == Group::Device)
                        .then_some(old_index);
                    let prev_sibling = old_index
                        .checked_sub(1)
                        .filter(|&i| after.get(i).is_some_and(|e| e.group == Group::Device));
                    cursor = next_sibling
                        .or(prev_sibling)
                        .or_else(|| Some(old_index.min(after.len() - 1)));
                    hide_reveal = cursor.is_some();
                }
            }
        }
        let hovered = |index: &usize| {
            remap(Some(*index)) == Some(*index) && same_above(&self.sections, &sections, *index)
        };
        let row = self.model.borrow().hovered.filter(hovered);
        let mark = self.model.borrow().mark_hovered.filter(hovered);
        // A heading that left the rail hands its place to the nearest one.
        let held = held.map(|at| {
            let old = self.sections.get(at).map(|section| &section.heading);
            let kept = sections.iter().position(|s| Some(&s.heading) == old);
            kept.unwrap_or(at)
        });
        let old = std::mem::replace(&mut self.sections, sections);
        self.folded.hidden = hidden;
        self.provider.update(
            &self.catalog,
            self.sections.clone(),
            theme_tags(&self.theme),
        );
        let mut model = self.model.borrow_mut();
        model.sections = Rc::new(self.provider.drawn.clone());
        model.folds.remap(&old, &self.sections);
        model.lit = remap(model.lit);
        model.hovered = row;
        model.mark_hovered = mark;
        model.mark_focused &= cursor.is_some();
        model.reveal_cursor |=
            hide_reveal || (cursor.is_some() && model.cursor != cursor && !model.folds.anchored);
        model.cursor = cursor;
        self.laid.replace_with(|laid| laid.outdated());
        drop(model);
        self.settle_heading(held);
        cx.notify();
    }

    pub(super) fn service_changed(&mut self, cx: &mut Context<Self>) {
        let service = self.places.read(cx);
        let reads = service.history_reads;
        let visits = service.history.clone();
        let retry_inspect = self.polling && self.inspect_deferred && !service.favourites.inspecting;
        self.rebuild(cx);
        let mut notify = false;
        if reads > self.history_seen {
            self.history_seen = reads;
            if let Some(mut request) = self.recent_pending.take() {
                request.event = Event::Recent(visits);
                self.events.borrow_mut().push(request);
            }
            notify = true;
        }
        if retry_inspect {
            self.inspect_deferred = false;
            notify = true;
        }
        if notify {
            cx.notify();
        }
    }

    pub fn expect_hide_device(&mut self, device: &str) {
        self.pending_hide_device = (!device.is_empty()).then(|| device.to_owned());
    }
}

/// Whether nothing above row `index` came, went or moved, so a resting pointer is still on that row.
fn same_above(old: &[RailSection], new: &[RailSection], index: usize) -> bool {
    let mut first = 0;
    for (old, new) in old.iter().zip(new) {
        if old.heading != new.heading {
            return false;
        }
        if index < first + old.rows.len() {
            return true;
        }
        if old.rows.len() != new.rows.len() {
            return false;
        }
        first += old.rows.len();
    }
    false
}

#[cfg(test)]
#[path = "producer_recent_tests.rs"]
mod recent_tests;
