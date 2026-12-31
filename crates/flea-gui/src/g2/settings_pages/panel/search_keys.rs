//! The panel's standing search: its hits, the highlighted result and the keys typed while the field is open.
use super::{Panel, Press, Request, Side};
use crate::g2::settings_pages::{
    draw::{Line, Rows},
    view::SettingsView,
};
use flea::ui_logic_settings_pages::{
    edit::{self, Edit},
    pages::SECTIONS,
    rows::{focusable, Kind, Row},
};
use gpui::{div, prelude::*, Context, Div, KeyDownEvent, Stateful, Window};

impl Panel {
    pub(super) fn search_selection(&self) -> Option<(usize, String)> {
        let (section, row) = self.hit_target()?;
        Some((
            section,
            self.everything_rows(section).get(row)?.id.to_string(),
        ))
    }

    pub(super) fn restore_search_selection(&mut self, selected: Option<(usize, String)>) {
        let Some((section, id)) = selected else {
            return;
        };
        for hit in 0..self.hit_count() {
            if let Some((found, row)) = self.target_at(hit)
                && section == found
                && self
                    .everything_rows(found)
                    .get(row)
                    .is_some_and(|row| row.id == id)
            {
                self.hit = hit;
                break;
            }
        }
    }

    pub(in crate::g2::settings_pages) fn query_changed(&mut self, query: String) {
        self.query = Some(query);
        self.hit = 0;
        self.results_scroll = 0.;
        self.rebuild();
    }

    pub(crate) fn searching(&self) -> bool {
        self.query.as_deref().is_some_and(|query| !query.is_empty())
    }

    /// A section's rows as the standing search read them.
    pub fn everything_rows(&self, section: usize) -> &[Row] {
        self.everything
            .iter()
            .find(|(index, _)| *index == section)
            .map_or(&[], |(_, rows)| rows)
    }

    pub(super) fn hit_count(&self) -> usize {
        self.results
            .iter()
            .map(|group| group.hits.len().max(1))
            .sum()
    }

    /// The section and row the highlighted result opens at.
    pub fn hit_target(&self) -> Option<(usize, usize)> {
        self.target_at(self.hit)
    }

    pub(in crate::g2::settings_pages) fn target_at(
        &self,
        mut left: usize,
    ) -> Option<(usize, usize)> {
        for group in &self.results {
            let span = group.hits.len().max(1);
            if left < span {
                let row = group.hits.get(left).map(|hit| hit.row).or(group.heading)?;
                return Some((group.section, row));
            }
            left -= span;
        }
        None
    }

    pub fn open_hit(&mut self) {
        let Some((section, row)) = self.hit_target() else {
            return;
        };
        let plugin = (SECTIONS[section].id == "plugins")
            .then(|| self.everything_rows(section).get(row))
            .flatten()
            .and_then(|row| row.id.split_once('/'))
            .map(|(plugin, row)| Request::OpenPlugin(plugin.into(), row.into()));
        self.requests.extend(plugin);
        self.query = None;
        self.results.clear();
        self.show_section(SECTIONS[section].id);
        self.side = Side::Pane;
        if row < self.rows.len() {
            self.cursor = super::navigation::search_cursor(&self.rows, row);
        }
        self.reveal();
    }

    /// A filtered control edits its original row against the same store as the unfiltered pane.
    pub(crate) fn press_hit(&mut self, hit: usize, target: Press) {
        let Some((section, index)) = self.target_at(hit) else {
            return;
        };
        self.hit = hit;
        if SECTIONS[section].id == "plugins" {
            return self.open_hit();
        }
        let Some(row) = self.everything_rows(section).get(index) else {
            return;
        };
        if row.kind == Kind::TagName && target == Press::Row {
            self.open_hit();
            self.begin_tag_edit(self.cursor);
            return;
        }
        let data = self.store.document();
        let change = match target {
            Press::Row => edit::activate(SECTIONS[section].id, row, data, self.facts.base_size),
            Press::Step => edit::step(row, data, self.facts.base_size, 1),
            Press::Pick(stop) => edit::pick(row, data, self.facts.base_size, stop),
            _ => return,
        };
        if matches!(change, Edit::Open(_)) {
            self.query = None;
            self.results.clear();
        }
        self.apply(change);
    }

    pub(crate) fn press_shown(&mut self, index: usize, hit: Option<usize>, target: Press) {
        if let Some(hit) = hit {
            self.press_hit(hit, target);
        } else {
            self.press(index, target);
        }
    }

    pub(super) fn search_key(&mut self, key: &str, text: &str) {
        let query = self.query.get_or_insert_with(String::new);
        match key {
            "escape" => {
                self.query = None;
                self.results.clear();
                self.bump_generation();
                return;
            }
            "backspace" if query.is_empty() => {
                self.query = None;
                self.bump_generation();
                return;
            }
            "backspace" => {
                query.pop();
            }
            "down" => self.hit = (self.hit + 1).min(self.hit_count().saturating_sub(1)),
            "up" => self.hit = self.hit.saturating_sub(1),
            "enter" => return self.open_hit(),
            _ if flea::ui_logic_settings_pages::sheetkeys::is_printable(text) => {
                query.push_str(text)
            }
            _ => return,
        }
        if matches!(key, "up" | "down") {
            self.hit_moved = true;
            return;
        }
        self.hit = 0;
        self.results_scroll = 0.;
        self.rebuild();
    }
}

fn row_cursor(row: &Row) -> gpui::CursorStyle {
    if !row.url.is_empty() && focusable(row) && !row.inert {
        gpui::CursorStyle::PointingHand
    } else {
        gpui::CursorStyle::Arrow
    }
}

fn row_hoverable(line: &Line<'_>) -> bool {
    !line.lifted
        && (line.hit.is_some() || (line.index.is_some() && focusable(line.row) && !line.row.inert))
}

impl Line<'_> {
    pub(in crate::g2::settings_pages) fn hoverable(&self, cx: &gpui::App) -> bool {
        row_hoverable(self) && crate::list::hover_wash::HoverWash::on(cx)
    }
}

impl Rows<'_> {
    /// Hover is paint only. Keys keep their row until a press or explicit navigation.
    pub(in crate::g2::settings_pages) fn pointer(
        &self,
        base: Stateful<Div>,
        line: &Line<'_>,
        cx: &mut Context<SettingsView>,
    ) -> Stateful<Div> {
        let row = line.row;
        let segment = row.kind == Kind::Choice && line.segment && row.labels.len() > 1;
        let steps = row.kind == Kind::Choice && !segment;
        let menu = steps && !row.labels.is_empty();
        let clicks = steps
            || matches!(
                row.kind,
                Kind::Action | Kind::Group | Kind::Favourite | Kind::TagName
            );
        let row_label = if steps || row.kind == Kind::TagName {
            let value = row.value.resolve(&self.view.panel.catalog);
            if value.is_empty() {
                self.text(row)
            } else {
                format!("{} ({value})", self.text(row))
            }
        } else {
            self.text(row)
        };
        let base =
            crate::controls::hover_row(base, self.ink.controls, line.lifted, line.hoverable(cx));
        if line.checkbox_state().is_some() {
            return self.control_target(
                base.cursor(row_cursor(row)),
                line,
                Press::Row,
                self.text(row),
                None,
                cx,
            );
        }
        let generation = self.view.panel.generation;
        if let Some(hit) = line.hit {
            let base = crate::accessibility::button(
                base.cursor(row_cursor(row)),
                row_label,
                (!steps).then_some(line.lifted),
                true,
            );
            return base.on_click(cx.listener(move |view, event, window, cx| {
                let Some(row) = view.shown_row(generation, hit, Some(hit)) else {
                    return;
                };
                if matches!(event, gpui::ClickEvent::Mouse(_))
                    && !view.probe.row_has_pointer_room(&row.id)
                {
                    return;
                }
                let inert = row.inert;
                if menu && view.open_choice(generation, hit, Some(hit), window, cx) {
                    window.focus(&view.focus, cx);
                    return;
                }
                if clicks && !inert {
                    view.panel.press_hit(hit, Press::Row);
                    if view.panel.editing_tag() {
                        window.focus(&view.focus, cx);
                    }
                } else {
                    view.panel.hit = hit;
                    view.panel.open_hit();
                }
                view.flush(cx);
            }));
        }
        let Some(index) = line.index.filter(|_| focusable(row) && !row.inert) else {
            return base.when(steps, |base| {
                crate::accessibility::button(base, row_label, None, false)
            });
        };
        let panel = &self.view.panel;
        let active = line.lifted && panel.query.is_none() && !panel.editing_tag();
        base.cursor(row_cursor(row)).when(clicks, |base| {
            crate::accessibility::button(base, row_label, (!steps).then_some(line.lifted), true)
                .when(active, |base| base.aria_active_descendant())
                .on_click(cx.listener(move |view, event, window, cx| {
                    let Some(row) = view.shown_row(generation, index, None) else {
                        return;
                    };
                    if matches!(event, gpui::ClickEvent::Mouse(_))
                        && !view.probe.row_has_pointer_room(&row.id)
                    {
                        return;
                    }
                    if menu {
                        if view.open_choice(generation, index, None, window, cx) {
                            window.focus(&view.focus, cx);
                        }
                        return;
                    }
                    if focusable(row) && !row.inert {
                        view.panel.press(index, Press::Row);
                        if view.panel.editing_tag() {
                            window.focus(&view.focus, cx);
                        }
                        view.flush(cx);
                    }
                }))
        })
    }
}

impl SettingsView {
    pub(in crate::g2::settings_pages) fn search_footer<'a>(
        &'a self,
        lines: &[Line<'_>],
    ) -> Option<Line<'a>> {
        if self.panel.save_error.is_none() || lines.iter().any(|line| line.row.footer) {
            return None;
        }
        self.panel
            .rows
            .iter()
            .find(|row| row.footer)
            .or_else(|| self.panel.everything_rows(0).iter().find(|row| row.footer))
            .map(|row| Line::result(row, None, None, false))
    }

    pub(in crate::g2::settings_pages) fn search_clear(
        &self,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let control = self
            .probe
            .attach(div(), "search-clear")
            .id("settings-search-clear");
        super::super::input_host::clear_button(control, self, cx, |view, cx| {
            view.editor.clear();
            view.panel.query_changed(String::new());
            view.flush(cx);
        })
    }

    /// Plugin cards and menus keep their keys when Settings checks for a search shortcut.
    pub(in crate::g2::settings_pages) fn search_capture(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let stroke = &event.keystroke;
        if self.choice_menu.opened() {
            self.choice_key(&stroke.key, window, cx);
            cx.stop_propagation();
            return;
        }
        let text = stroke.key_char.as_deref().unwrap_or("");
        let plain =
            !stroke.modifiers.control && !stroke.modifiers.alt && !stroke.modifiers.platform;
        let slash = plain
            && text == "/"
            && self.panel.section == "plugins"
            && self.plugins.as_ref().is_some_and(|plugin| {
                let pane = plugin.read(cx);
                *pane.page().card() == crate::g2::plugin_settings::page::Card::None
                    && !pane.menu_shows()
            });
        if self.query_key(event, window, cx) {
            return;
        }
        if slash {
            self.panel.key(&stroke.key, text, stroke.modifiers.shift);
            window.focus(&self.focus, cx);
            self.flush(cx);
            cx.stop_propagation();
        }
    }
}

#[test]
fn only_enabled_external_about_rows_take_the_hand() {
    use gpui::CursorStyle::{Arrow, PointingHand};

    let rows = super::about::rows(&Default::default(), false, "English", Vec::new());
    let links: Vec<_> = rows
        .iter()
        .filter(|row| row_cursor(row) == PointingHand)
        .map(|row| row.id.as_str())
        .collect();
    assert_eq!(links, ["reportIssue", "support"]);
    for mut row in rows {
        row.inert = true;
        assert_eq!(row_cursor(&row), Arrow);
        row.inert = false;
        row.available = false;
        assert_eq!(row_cursor(&row), Arrow);
    }
}

#[cfg(test)]
#[path = "search_keys_tests.rs"]
mod tests;
