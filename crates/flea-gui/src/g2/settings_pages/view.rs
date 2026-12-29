//! Draws the Settings card over its ground: the head, the rail with its search field, and the pane's rows or results.
use super::draw::{Line, Rows};
use super::geometry::{self as g, Scale};
use super::input::{Editor, Host};
use super::marks;
use super::panel::{Panel, Side};
use super::seams::{Ink, Request};
use crate::list::Typeface;
use flea::ui_logic_settings_pages::{
    pages::SECTIONS,
    rows::{Kind, Row},
};
use gpui::{
    div, linear_color_stop, linear_gradient, prelude::*, px, Context, Div, EventEmitter,
    FocusHandle, KeyDownEvent, MouseButton, MouseUpEvent, Render, ScrollEvent, Stateful, Window,
};

#[cfg(test)]
#[path = "m9_g2rows_02_view_tests.rs"]
mod m9_g2rows_02;

pub struct SettingsView {
    pub(super) editor: Editor,
    pub(super) choice_menu: super::choice_menu::ChoiceMenu,
    pub panel: Panel,
    pub focus: FocusHandle,
    pub typeface: Typeface,
    pub probe: super::probe::Probe,
    pub cover: super::cover::Cover,
    pub plugins: Option<gpui::Entity<crate::g2::plugin_settings::view::PluginsPane>>,
}

impl EventEmitter<Request> for SettingsView {}

impl SettingsView {
    pub fn new(panel: Panel, cx: &mut Context<Self>) -> Self {
        Self {
            panel,
            editor: Editor::default(),
            choice_menu: Default::default(),
            plugins: None,
            probe: super::probe::Probe::default(),
            cover: super::cover::Cover::default(),
            focus: cx.focus_handle(),
            typeface: Typeface::omarchy_default(),
        }
    }

    pub(crate) fn begin_showing(&mut self) {
        // Keep the entry's generation so callbacks from a closed session stay stale.
        self.editor.retired = false;
        self.choice_menu = Default::default();
        self.panel.icon_packs_requested = false;
        self.panel.cancel_tag_edit();
        self.panel.choose(self.panel.section);
        self.panel.side = Side::Pane;
    }

    fn settle_grip(&mut self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.panel.grip.is_some() {
            let y = self.content_y(event.position.y);
            self.panel.drop_grip(y);
            self.flush(cx);
        }
    }

    /// How far down the pane's content a pointer is, whatever the pane scrolled or the card moved since a press.
    pub(super) fn content_y(&self, y: gpui::Pixels) -> f32 {
        let clip = self.probe.bounds("pane-clip").unwrap_or_default();
        f32::from(y - clip.top()) + self.panel.scroll
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.query_key(event, window, cx) || self.tag_edit_key(event, window, cx) {
            return;
        }
        if super::plugins::key(self, event, window, cx) {
            return;
        }
        let stroke = &event.keystroke;
        if self.open_choice_on_key(stroke, window, cx) {
            cx.stop_propagation();
            return;
        }
        // A query types its text; otherwise the panel navigates, mirrored with the window.
        let mirrored = window.layout_mirrored() && self.panel.query.is_none();
        let (key, text) = self.panel.key_input(event, window.modifiers(), mirrored);
        self.panel.key(&key, &text, stroke.modifiers.shift);
        self.flush(cx);
        cx.stop_propagation();
    }

    /// Hands every request the panel queued to the host and redraws.
    pub(super) fn flush(&mut self, cx: &mut Context<Self>) {
        let requests = self.panel.take_requests();
        if requests.contains(&Request::Close) {
            self.panel.leave_tag_edit();
            self.editor.retire();
        }
        self.sync_editor();
        self.sync_plugin_input(cx);
        for request in requests {
            cx.emit(request);
        }
        cx.notify();
    }

    /// The pane's lines: the section's rows, or while a query stands each result group's heading and hits.
    fn lines(&self) -> Vec<Line<'_>> {
        if !self.panel.searching() {
            let pane_has_keys = self.panel.side == Side::Pane && self.panel.query.is_none();
            let (cursor, rows) = (self.panel.cursor, &self.panel.rows);
            return rows
                .iter()
                .enumerate()
                .map(|(index, row)| Line::row(row, index, pane_has_keys && index == cursor))
                .collect();
        }
        let mut out = Vec::new();
        let mut hit = 0;
        for group in &self.panel.results {
            let rows = self.panel.everything_rows(group.section);
            if let Some(heading) = group.heading {
                // A group with no rows of its own is one result, its heading.
                let own = group.hits.is_empty().then_some(hit);
                let mut line = Line::result(
                    &rows[heading],
                    group.heading_run,
                    own,
                    own == Some(self.panel.hit),
                );
                line.section = Some(self.panel.catalog.tr(SECTIONS[group.section].label));
                out.push(line);
            }
            if group.hits.is_empty() {
                hit += 1;
            }
            for found in &group.hits {
                out.push(Line::result(
                    &rows[found.row],
                    found.run,
                    Some(hit),
                    hit == self.panel.hit,
                ));
                hit += 1;
            }
        }
        if let Some(footer) = self.search_footer(&out) {
            out.push(footer);
        }
        out
    }

    pub(super) fn hint_units(&self, row: &Row, width: f32, window: &Window) -> Vec<String> {
        let text = row.label.resolve(&self.panel.catalog);
        let rtl = self.panel.catalog.locale().right_to_left;
        let room = self.hint_room(row, width);
        super::hint_bidi::hint_units_in(&text, rtl, room, |unit| self.unit_width(unit, window))
    }

    fn pane(&mut self, ink: &Ink, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        if self.panel.section == "plugins"
            && !self.panel.searching()
            && let Some(view) = &self.plugins
        {
            view.update(cx, |pane, cx| {
                let width = Some(self.panel.pane.0);
                if pane.pane_width != width {
                    pane.pane_width = width;
                    cx.notify();
                }
            });
            return div()
                .id("settings-pane")
                .on_mouse_down(MouseButton::Left, cx.listener(super::plugins::pointer_down))
                .relative()
                .flex_1()
                .h_full()
                .child(view.clone());
        }
        let mut lines = self.lines();
        let searching = self.panel.searching();
        let width = self.panel.pane.0;
        for line in &mut lines {
            line.lifted &= window.is_window_active() && !self.choice_menu.opened();
            line.segment = line.row.kind == Kind::Choice && self.fits(line.row, width, window);
            let room = self.room(line.row, line.segment, width, window);
            line.summary = self.summary(line.row, room.value, window);
            line.room = Some(room);
            super::draw::user_keys::measure(
                line,
                &self.typeface,
                &self.panel.catalog,
                window,
                width,
            );
            if line.row.kind == Kind::Hint && !line.row.elide_right {
                line.units = self.hint_units(line.row, width, window);
            }
        }
        let results: Option<Vec<Row>> =
            searching.then(|| lines.iter().map(|line| line.row.clone()).collect());
        let heights = if let Some(rows) = &results {
            let measured = self.measure(
                lines.iter().map(|line| (line.row, line.bold_run())),
                width,
                window,
            );
            g::heights(rows, &measured, self.panel.scale)
        } else {
            self.panel.heights()
        };
        let (_, height) = self.panel.pane;
        // The highlighted result's lines, from its group's heading when it is the group's first hit.
        let hit = lines
            .iter()
            .position(|line| searching && line.hit == Some(self.panel.hit))
            .map(|at| {
                let heading = at > 0 && lines[at - 1].hit.is_none();
                (if heading { at - 1 } else { at }, at)
            });
        let no_results = self
            .panel
            .query
            .as_ref()
            .filter(|_| searching && self.panel.results.is_empty())
            .map(|query| {
                self.probe.attach(
                    div()
                        .px(px(self.panel.scale.of(g::PAD_X)))
                        .pt(px(self.panel.scale.of(g::GAP)))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_color(ink.muted)
                        .child(
                            self.panel
                                .catalog
                                .tr_args("search.nothing_matches", &[query]),
                        ),
                    "search-empty",
                )
            });
        let body = Rows {
            view: self,
            ink,
            heights: &heights,
        }
        .draw(&lines, window, cx);
        let scroll = if searching {
            self.panel.results_laid_out(&heights, hit)
        } else {
            self.panel.scroll
        };
        let rows = results.as_deref().unwrap_or(&self.panel.rows);
        let fade =
            super::panel::Panel::fade_height(rows, &heights, scroll, height, self.panel.scale);
        self.probe
            .attach(div(), "pane")
            .id("settings-pane")
            .relative()
            .flex_1()
            .h_full()
            .pb(px(self.panel.scale.of(g::PANE_FOOT)))
            .on_scroll(cx.listener(|view, event: &ScrollEvent, _, cx| {
                view.panel.wheel(super::wheel::travel(event.delta));
                cx.notify();
            }))
            .child(
                self.probe
                    .attach(div(), "pane-clip")
                    .relative()
                    .size_full()
                    .overflow_hidden()
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(px(-scroll))
                            .flex()
                            .flex_col()
                            .children(body)
                            .children(no_results),
                    )
                    .when(fade > 0., |pane| {
                        pane.child(
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .bottom_0()
                                .h(px(fade))
                                .bg(linear_gradient(
                                    180.,
                                    linear_color_stop(ink.surface.opacity(0.), 0.),
                                    linear_color_stop(ink.surface, 1.),
                                )),
                        )
                    }),
            )
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_editor();
        self.sync_plugin_input(cx);
        self.probe.clear();
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        let ink = Ink::inherited(&window.text_style(), theme);
        self.sync_choice_menu(window.viewport_size());
        let band = crate::window::title_band::band(window, cx);
        let viewport = crate::window::title_band::room(window, cx);
        let s = Scale::at(&self.typeface);
        self.panel.set_scale(s);
        let (window_w, window_h) = (f32::from(viewport.width), f32::from(viewport.height));
        let width = g::pane_size(g::card_size(window_w, window_h, 0., s).0, 0., s).0;
        let lines = self.measure(self.panel.rows.iter().map(|row| (row, None)), width, window);
        // The card is as tall as View drawn at this width, so a wrapped hint never leaves View scrolling.
        let view = (self.panel.section != "view").then(|| self.panel.section_rows("view"));
        let (rows, view_lines) = match &view {
            Some(rows) => (
                rows,
                self.measure(rows.iter().map(|row| (row, None)), width, window),
            ),
            None => (&self.panel.rows, lines.clone()),
        };
        self.panel.view_height = g::heights(rows, &view_lines, s).iter().sum();
        let (card_w, card_h) = g::card_size(window_w, window_h, self.panel.view_height, s);
        let pane = g::pane_size(card_w, card_h, s);
        self.panel.laid_out(pane, lines);
        let corner = self.panel.facts.corner;
        let left = ((window_w - card_w) / 2.).round();
        let top = ((window_h - card_h) / 2.).round();
        let card = gpui::Bounds::new(
            gpui::point(px(left), band + px(top)),
            gpui::size(px(card_w), px(card_h)),
        );
        self.cover.set(Some(card));
        let plugin_card = self.plugin_card(window, cx);
        let dimmed = plugin_card.is_some();
        marks::ground(
            div()
                .on_children_prepainted(self.probe.first_child("card"))
                // The main card and plugin dialogs share this focus handle.
                .id("settings-ground")
                .role(gpui::Role::Group)
                .track_focus(&self.focus),
            cx.listener(|view, _, _, cx| {
                view.panel.requests.push(Request::Close);
                view.flush(cx);
            }),
        )
        .capture_key_down(cx.listener(Self::search_capture))
        .on_key_down(cx.listener(Self::key_down))
        .size_full()
        .relative()
        .bg(ink.scrim)
        .font_family(self.typeface.font.family.clone())
        .text_size(self.typeface.body)
        .text_color(ink.foreground)
        // Released over the card or off it, after a key or not, a held grip always settles.
        .on_mouse_up(MouseButton::Left, cx.listener(Self::settle_grip))
        .on_mouse_up_out(MouseButton::Left, cx.listener(Self::settle_grip))
        .child(marks::card(
            self.dialog()
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(card_w))
                .h(px(card_h))
                .flex()
                .flex_col()
                .overflow_hidden()
                .bg(ink.surface)
                .border_1()
                .border_color(ink.muted_frame)
                .rounded(px(corner))
                .child(self.head(&ink, cx))
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .child(self.rail(&ink, window, cx))
                        .child(self.pane(&ink, window, cx)),
                )
                .when(dimmed, |sheet| {
                    sheet.child(div().absolute().inset_0().rounded(px(corner)).bg(ink.scrim))
                }),
        ))
        .child(self.probe.attach(div().absolute().inset_0(), "ground"))
        .children(plugin_card)
        .children(self.choice_overlay(window, cx))
    }
}
