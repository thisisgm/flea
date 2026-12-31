//! One Settings pane row per kind, as ui/SettingsRow.qml draws it at the settings boards' measures.
use super::geometry::{self as g, Scale, GAP, KEY_COLUMNS, MARK_SLOT, PAD_X};
use super::marks::{mark, washed};
use super::panel::Press;
use super::seams::Ink;
use super::view::SettingsView;
use flea::ui_logic_settings_pages::{
    rows::{Kind, Master, Role, Row},
    search::Run,
};
use gpui::{
    div, prelude::*, px, AnyElement, Context, Div, FontWeight, HighlightStyle, Hsla, SharedString,
    StyledText,
};

mod checkbox;
mod controls;
mod favourite;
mod hint;
mod ruler;
mod tag_name;
pub(super) mod user_keys;

/// The key column of the Settings > Keys board's preview.
pub const KEYS_W: f32 = 48.;

/// One pane line: a section row at its index, or a search result with its typed run and its hit number.
pub struct Line<'a> {
    pub row: &'a Row,
    pub index: Option<usize>,
    pub hit: Option<usize>,
    pub run: Option<Run>,
    pub lifted: bool,
    /// The section a result group came from, named at the heading's end.
    pub section: Option<String>,
    /// Whether every option of a choice fits beside its label, decided from shaped widths.
    pub segment: bool,
    /// A key preview's key column, widened from shaped widths only where a user chord outgrows the board's 48.
    pub keys_w: f32,
    pub key_columns: usize,
    /// A control row's value and caption caps from shaped widths, so the drawn label keeps the room it was measured in.
    pub room: Option<g::Room>,
    /// Precomputed control label line count from layout_line; 0 when not measured.
    pub label_lines: usize,
    /// Pre-elided two-line label when wrapping past LABEL_LINES.
    pub label_elided: Option<String>,
    /// Whole column names packed into the trailing value when one line cannot hold them.
    pub summary: Vec<String>,
    /// A wrapping hint's units as the pane places them, packed at the measured width.
    pub units: Vec<String>,
    /// Available heading width when a narrow group title wraps onto multiple lines.
    pub heading_room: Option<f32>,
}

impl<'a> Line<'a> {
    pub fn row(row: &'a Row, index: usize, lifted: bool) -> Self {
        Self {
            index: Some(index),
            ..Self::result(row, None, None, lifted)
        }
    }

    pub fn result(row: &'a Row, run: Option<Run>, hit: Option<usize>, lifted: bool) -> Self {
        Self {
            row,
            index: None,
            hit,
            run,
            lifted,
            section: None,
            segment: false,
            keys_w: KEYS_W,
            key_columns: KEY_COLUMNS,
            room: None,
            label_lines: 0,
            label_elided: None,
            summary: Vec::new(),
            units: Vec::new(),
            heading_room: None,
        }
    }

    /// The run its label draws bold, in characters: a lifted hit's only.
    pub fn bold_run(&self) -> Option<(usize, usize)> {
        let run = self.run.filter(|_| self.lifted)?;
        Some((run.start, run.length))
    }
}

impl SettingsView {
    pub(in crate::g2::settings_pages) fn shown_row(
        &self,
        generation: u64,
        index: usize,
        hit: Option<usize>,
    ) -> Option<&Row> {
        if self.editor.retired
            || self.panel.generation != generation
            || self.panel.searching() != hit.is_some()
        {
            return None;
        }
        if let Some(hit) = hit {
            self.panel
                .target_at(hit)
                .and_then(|(section, at)| self.panel.everything_rows(section).get(at))
        } else {
            self.panel.rows.get(index)
        }
    }
}

pub use super::marks::check;

pub struct Rows<'v> {
    pub view: &'v SettingsView,
    pub ink: &'v Ink,
    pub heights: &'v [f32],
}

impl Rows<'_> {
    pub(super) fn text(&self, row: &Row) -> String {
        row.label.resolve(&self.view.panel.catalog)
    }

    fn corner(&self) -> f32 {
        self.view.panel.facts.corner
    }

    /// The text size the pane measures at.
    fn s(&self) -> Scale {
        self.view.panel.scale
    }

    /// A board measure at the text size.
    fn px(&self, board: f32) -> gpui::Pixels {
        px(self.s().of(board))
    }

    /// The same icon slot is used for each control, including search results.
    fn slot(&self, row: &Row) -> Div {
        let urgent = row.role == Role::Error;
        let ink = if urgent {
            self.ink.error
        } else if row.glyph == "maximize" {
            self.ink.row_icon(self.ink.muted_frame, 4.5)
        } else {
            self.ink.muted_frame
        };
        let s = self.s();
        let drawn = match (row.mark, super::option_icons::name(row)) {
            ("", "") => None,
            ("", "arrow-left")
                if crate::locale_geometry::Direction::from_locale(
                    self.view.panel.catalog.locale(),
                )
                .is_rtl() =>
            {
                Some(mark("arrow-right", s.of(g::ROW_MARK), ink))
            }
            ("", glyph) => Some(mark(glyph, s.of(g::ROW_MARK), ink)),
            ("flea", _) => Some(mark("flea", s.of(g::ROW_MARK), ink)),
            (brand, _) => Some(mark(brand, s.of(g::BRAND_MARK), ink)),
        };
        div()
            .w(self.px(MARK_SLOT))
            .h(self.px(g::ROW_MARK))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .children(drawn)
    }

    /// The row's label in the room its row leaves, never under one letter and the ellipsis; one line elides, and a wrapped one keeps its typed run in one styled text, so the run never stops the wrap.
    fn label(&self, line: &Line<'_>, ink: Hsla, wrapped: bool) -> Div {
        let id = line.row.id.clone();
        self.label_text(line, ink, wrapped)
            .debug_selector(move || format!("settings-label-{id}"))
            .flex_1()
            .min_w(self.view.typeface.body * g::LABEL_FLOOR)
            .overflow_hidden()
    }

    fn label_text(&self, line: &Line<'_>, ink: Hsla, wrapped: bool) -> Div {
        let run = line.run.map(|run| (run.start, run.length));
        let text = line
            .label_elided
            .clone()
            .unwrap_or_else(|| self.text(line.row));
        if !wrapped {
            let label = washed(&text, run, line.lifted, self.ink.wash14, 0.);
            return label.text_color(ink).whitespace_nowrap().text_ellipsis();
        }
        let at = |chars: usize| {
            text.char_indices()
                .nth(chars)
                .map_or(text.len(), |(byte, _)| byte)
        };
        let style = if line.bold_run().is_some() {
            HighlightStyle {
                font_weight: Some(FontWeight::BOLD),
                ..HighlightStyle::default()
            }
        } else {
            HighlightStyle {
                background_color: Some(self.ink.wash14),
                ..HighlightStyle::default()
            }
        };
        let runs: Vec<_> = run
            .and_then(|(start, length)| {
                let from = at(start);
                let to = at(start + length);
                (from < to).then_some((from..to, style))
            })
            .into_iter()
            .collect();
        let rtl = crate::locale_geometry::Direction::from_locale(self.view.panel.catalog.locale())
            .is_rtl();
        let label = div()
            .line_height(px(self.s().line(g::WRAP_LINE)))
            .text_color(ink)
            .child(StyledText::new(text).with_highlights(runs));
        // Mirror the whole box so a wrapped line's trailing space cannot shift its ink into the clip.
        if rtl {
            div().child(crate::locale_geometry::unmirrored(label.text_right()))
        } else {
            label
        }
    }

    pub fn draw(
        &self,
        lines: &[Line<'_>],
        window: &gpui::Window,
        cx: &mut Context<SettingsView>,
    ) -> Vec<AnyElement> {
        let ink = self.ink.focused_row();
        let focused = Rows { ink: &ink, ..*self };
        lines
            .iter()
            .enumerate()
            .map(|(at, line)| {
                let rows = if line.lifted { &focused } else { self };
                rows.line(line, at, window, cx)
            })
            .collect()
    }

    fn line(
        &self,
        line: &Line<'_>,
        at: usize,
        window: &gpui::Window,
        cx: &mut Context<SettingsView>,
    ) -> AnyElement {
        let row = line.row;
        let height = self.heights.get(at).copied().unwrap_or(self.s().row);
        let greyed = !row.available || (row.kind == Kind::Check && row.inert);
        let disabled = self.ink.greyed();
        let rows = Rows {
            ink: if greyed { &disabled } else { self.ink },
            ..*self
        };
        let base = super::probe::row_probe(self.view, &row.id)
            .id(("settings-line", at))
            .relative()
            .flex_none()
            .h(px(height));
        let selected = line.lifted && !greyed;
        if row.kind == Kind::Group {
            return self
                .group(base, line, at == 0, selected, cx)
                .into_any_element();
        }
        let base = self.row_selection(base, line, selected);
        let base = self.pointer(base, line, cx);
        match row.kind {
            Kind::Hint => rows.hint(base, line),
            Kind::Ruler => rows.ruler(base, line, cx),
            Kind::KeyPreview => self.key_preview(base, row, line.keys_w, line.key_columns),
            Kind::Hero => self.hero(base, row),
            Kind::Favourite => self.favourite(base, line, cx),
            Kind::TagName => self.tag_name(base, line, window, cx),
            _ => rows.control(
                base,
                line,
                height > self.s().control_row(row.kind),
                window,
                cx,
            ),
        }
        .into_any_element()
    }

    fn row_selection<E: Styled + ParentElement>(
        &self,
        row: E,
        line: &Line<'_>,
        selected: bool,
    ) -> E {
        let colors = self.ink.controls;
        if selected && line.hit.is_some() {
            row.bg(crate::controls::row_wash(colors, true, false))
        } else {
            let row = crate::controls::focus_row(row, colors, 0., selected);
            #[cfg(test)]
            let row = super::probe::focus_cue(self.view, row, &line.row.id, selected);
            row
        }
    }

    fn group(
        &self,
        base: gpui::Stateful<Div>,
        line: &Line<'_>,
        first: bool,
        selected: bool,
        cx: &mut Context<SettingsView>,
    ) -> gpui::Stateful<Div> {
        let row = line.row;
        let ink = self.ink;
        let catalog = &self.view.panel.catalog;
        let run = line.run.map(|run| (run.start, run.length));
        let mut end = div().flex().items_center().gap(self.px(GAP));
        if let Some(section) = &line.section {
            end = end.child(SharedString::from(section.clone()));
        } else if let Some(state) = line.checkbox_state() {
            let spacing = self.view.heading_spacing();
            end = end
                .child(washed(
                    &row.value.resolve(catalog),
                    None,
                    false,
                    ink.wash14,
                    spacing,
                ))
                .child(check(state, ink, self.corner(), self.s()));
        } else if !row.action.is_empty() {
            let colors = ink.controls;
            let label_ink =
                |fill| crate::palette::on_ground(colors.bright, crate::palette::color(fill), 7.05);
            let [rest, hover, ..] = colors.secondary;
            end = end.child(
                crate::controls::button_plate(
                    div().id("settings-group-action").bg(rest),
                    self.corner(),
                    label_ink(rest),
                    (hover, label_ink(hover)),
                )
                .flex()
                .items_center()
                .gap(self.px(8.))
                .h(px(self.s().segment_pill()))
                .px(self.px(9.))
                .child(super::marks::inherited_mark("plus", self.s().of(12.)))
                .child(SharedString::from(row.value.resolve(catalog))),
            );
        }
        let top = self.px(if first { 16. } else { 19. });
        let bottom = px(self.s().line(g::GROUP_BOTTOM));
        let title = match line.heading_room {
            Some(room) => self
                .view
                .heading_wrapped(&self.text(row), run, line.lifted, ink, room),
            None => self.view.heading(&self.text(row), run, line.lifted, ink),
        };
        let band = div()
            .id("settings-group-band")
            .flex()
            .items_center()
            .px(self.px(PAD_X))
            .py(bottom)
            .line_height(px(self.s().line(g::GROUP_LINE)))
            .text_size(self.view.typeface.caption)
            .text_color(ink.muted)
            .child(title.font_weight(FontWeight::BOLD))
            .child(div().flex_1())
            .child(end.flex_none());
        let band = self.row_selection(band, line, selected);
        base.flex()
            .flex_col()
            .when(!first, |group| {
                group.child(div().mt(self.px(7.)).h(px(1.)).flex_none().bg(ink.rule))
            })
            .child(self.pointer(band.mt((top - bottom).max(px(0.))), line, cx))
    }

    fn role_ink(&self, role: Role) -> Hsla {
        match role {
            Role::Error => self.ink.error,
            Role::Accent => self.ink.accent,
            Role::Foreground => self.ink.foreground,
            _ => self.ink.muted,
        }
    }
}
