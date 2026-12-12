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
    div, prelude::*, px, AnyElement, Context, Div, FontWeight, HighlightStyle, Hsla, MouseButton,
    MouseDownEvent, SharedString, StyledText,
};

mod controls;
mod hint;
mod ruler;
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
    /// A control row's value and caption caps from shaped widths, so the drawn label keeps the room it was measured in.
    pub room: Option<g::Room>,
    /// Whole column names packed into the trailing value when one line cannot hold them.
    pub summary: Vec<String>,
    /// A wrapping hint's units as the pane places them, packed at the measured width.
    pub units: Vec<String>,
}

impl<'a> Line<'a> {
    pub fn row(row: &'a Row, index: usize, lifted: bool) -> Self {
        Self {
            row,
            index: Some(index),
            hit: None,
            run: None,
            lifted,
            section: None,
            segment: false,
            keys_w: KEYS_W,
            room: None,
            summary: Vec::new(),
            units: Vec::new(),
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
            room: None,
            summary: Vec::new(),
            units: Vec::new(),
        }
    }

    /// The run its label draws bold, in characters: a lifted hit's only.
    pub fn bold_run(&self) -> Option<(usize, usize)> {
        let run = self.run.filter(|_| self.lifted)?;
        Some((run.start, run.length))
    }
}

pub use super::marks::check;

fn row_state(row: &Row) -> Master {
    if row.on {
        Master::All
    } else {
        Master::None
    }
}

pub struct Rows<'v> {
    pub view: &'v SettingsView,
    pub ink: &'v Ink,
    pub heights: &'v [f32],
}

impl Rows<'_> {
    fn text(&self, row: &Row) -> String {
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
        let text = self.text(line.row);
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
            .map(|(start, length)| (at(start)..at(start + length), style))
            .into_iter()
            .collect();
        div()
            .line_height(px(self.s().line(g::WRAP_LINE)))
            .text_color(ink)
            .child(StyledText::new(text).with_highlights(runs))
    }

    pub fn draw(&self, lines: &[Line<'_>], cx: &mut Context<SettingsView>) -> Vec<AnyElement> {
        lines
            .iter()
            .enumerate()
            .map(|(at, line)| self.line(line, at, cx))
            .collect()
    }

    fn line(&self, line: &Line<'_>, at: usize, cx: &mut Context<SettingsView>) -> AnyElement {
        let row = line.row;
        let height = self.heights.get(at).copied().unwrap_or(self.s().row);
        let greyed = !row.available || (row.kind == Kind::Check && row.inert);
        let base = super::probe::row_probe(self.view, &row.id)
            .id(("settings-line", at))
            .relative()
            .flex_none()
            .h(px(height))
            .when(greyed, |line| line.opacity(0.55))
            .when(line.lifted, |line| line.bg(self.ink.hover));
        let base = self.pointer(base, line, cx);
        match row.kind {
            Kind::Group => self.group(base, line, at == 0, cx),
            Kind::Hint => self.hint(base, line),
            Kind::Ruler => self.ruler(base, line, cx),
            Kind::KeyPreview => self.key_preview(base, row, line.keys_w),
            Kind::Hero => self.hero(base, row),
            Kind::Favourite => self.favourite(base, line, cx),
            _ => self.control(base, line, height > self.s().row, cx),
        }
        .into_any_element()
    }

    fn group(
        &self,
        base: gpui::Stateful<Div>,
        line: &Line<'_>,
        first: bool,
        cx: &mut Context<SettingsView>,
    ) -> gpui::Stateful<Div> {
        let row = line.row;
        let ink = self.ink;
        let catalog = &self.view.panel.catalog;
        let run = line.run.map(|run| (run.start, run.length));
        let mut end = div()
            .h(self.px(14.))
            .flex()
            .items_center()
            .gap(self.px(GAP));
        if let Some(section) = &line.section {
            end = end.child(SharedString::from(section.clone()));
        } else if row.master {
            let spacing = self.view.heading_spacing();
            end = end
                .child(washed(
                    &row.value.resolve(catalog),
                    None,
                    false,
                    ink.wash14,
                    spacing,
                ))
                .child(check(row.state, ink, self.corner(), self.s()));
        } else if !row.action.is_empty() {
            end = end.child(
                div()
                    .flex()
                    .items_center()
                    .gap(self.px(8.))
                    .text_color(ink.foreground)
                    .child(mark("plus", self.s().of(12.), ink.foreground))
                    .child(SharedString::from(row.value.resolve(catalog))),
            );
        }
        let _ = cx;
        base.flex()
            .flex_col()
            .when(!first, |group| {
                group.child(div().mt(self.px(7.)).h(px(1.)).bg(ink.rule))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .px(self.px(PAD_X))
                    .pt(self.px(if first { 16. } else { 19. }))
                    .pb(px(self.s().line(7.8)))
                    .line_height(px(self.s().line(g::GROUP_LINE)))
                    .text_size(self.view.typeface.caption)
                    .text_color(ink.muted)
                    .child(
                        self.view
                            .heading(&self.text(row), run, line.lifted, ink)
                            .font_weight(FontWeight::BOLD),
                    )
                    .child(div().flex_1())
                    .child(end),
            )
    }

    fn role_ink(&self, role: Role) -> Hsla {
        match role {
            Role::Error => self.ink.error,
            Role::Accent => self.ink.accent,
            Role::Foreground => self.ink.foreground,
            _ => self.ink.muted,
        }
    }

    fn hero(&self, base: gpui::Stateful<Div>, row: &Row) -> gpui::Stateful<Div> {
        let catalog = &self.view.panel.catalog;
        base.pt(self.px(14.))
            .flex()
            .flex_col()
            .items_center()
            .gap(self.px(GAP))
            .text_color(self.ink.foreground)
            .child(mark("flea", self.s().of(38.), self.ink.accent))
            .child(
                div()
                    .line_height(self.px(20.))
                    .font_weight(FontWeight::BOLD)
                    .child(SharedString::from(row.label.resolve(catalog))),
            )
            .child(
                div()
                    .line_height(self.px(16.))
                    .text_size(self.view.typeface.caption)
                    .child(SharedString::from(row.value.resolve(catalog))),
            )
    }

    fn favourite(
        &self,
        base: gpui::Stateful<Div>,
        line: &Line<'_>,
        cx: &mut Context<SettingsView>,
    ) -> gpui::Stateful<Div> {
        let row = line.row;
        let ink = self.ink;
        let error = !row.error.is_empty();
        let shown = if row.display.is_empty() {
            row.value.resolve(&self.view.panel.catalog)
        } else {
            row.display.clone()
        };
        let index = line.index;
        let button = |id: &'static str, glyph: &'static str| {
            div()
                .id((id, index.unwrap_or(0)))
                .size(self.px(24.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .child(mark(glyph, self.s().of(19.), ink.muted_frame))
        };
        let width = self.view.panel.pane.0;
        base.flex()
            .items_center()
            .gap(self.px(GAP))
            .px(self.px(PAD_X))
            .child(
                div()
                    .w(self.px(MARK_SLOT))
                    .flex()
                    .justify_center()
                    .child(mark(
                        if row.glyph.is_empty() {
                            "folder"
                        } else {
                            row.glyph
                        },
                        self.s().of(g::ROW_MARK),
                        if error { ink.error } else { ink.muted_frame },
                    )),
            )
            .child(self.label(line, if error { ink.error } else { ink.foreground }, false))
            .child(
                div()
                    .max_w(px(width * 0.46))
                    .text_size(self.view.typeface.caption)
                    .text_color(if error { ink.error } else { ink.muted })
                    .whitespace_nowrap()
                    .text_ellipsis_middle()
                    .child(SharedString::from(shown)),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .child(self.favourite_control(
                        index,
                        &row.id,
                        "drag",
                        button("settings-grip", "list").when_some(index, |grip, index| {
                            // The press is held until the button comes up anywhere in the window, which counts the rows passed.
                            grip.on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |view, event: &MouseDownEvent, _, cx| {
                                    view.panel.grip = Some((index, f32::from(event.position.y)));
                                    cx.stop_propagation();
                                }),
                            )
                        }),
                    ))
                    .child(self.favourite_control(
                        index,
                        &row.id,
                        "remove",
                        button("settings-remove", "x").when_some(index, |remove, index| {
                            remove.on_click(cx.listener(move |view, _, _, cx| {
                                view.panel.press(index, Press::Remove);
                                view.flush(cx);
                            }))
                        }),
                    )),
            )
    }

    /// A grip or remove control reports its centre to the settings reader only while its row shows it.
    fn favourite_control(
        &self,
        index: Option<usize>,
        row: &str,
        part: &str,
        control: gpui::Stateful<Div>,
    ) -> Div {
        let wrap = div().relative().child(control);
        match index {
            Some(_) => self.view.probe.attach(wrap, format!("{row}:{part}")),
            None => wrap,
        }
    }
}
