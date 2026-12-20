//! The Plugins pane as GPUI draws it: Settings rows at the boards' metrics, the Add and Remove cards, keys and clicks.
use super::mark::{metrics as m, value as row_value};
use super::page::{Card, Key, PluginsPage};
use super::seam::{Effect, PluginsWire, Tokens};
use crate::g2::settings_pages::{
    geometry::{Scale, PANE_FOOT},
    input::{Editor, Host},
};
use flea::i18n::I18n;
use flea::ui_logic_plugin_settings::pages::{Row, UPDATE_ID};
use gpui::{
    div, prelude::*, px, Context, Div, EventEmitter, FocusHandle, SharedString, Stateful, Window,
};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

mod choice;
mod parts;
mod preview;

fn toggle_target(row: AnyRow, label: &str, on: bool, enabled: bool, cursor: bool) -> AnyRow {
    crate::accessibility::checkbox(row, label.to_owned(), on.into(), enabled)
        .when(enabled && cursor, |row| row.aria_active_descendant())
}

pub struct PluginsPane {
    pub(super) editor: Editor,
    pub(super) input_focus: FocusHandle,
    pub(super) input_enabled: bool,
    pub(super) input_typeface: crate::list::Typeface,
    pub(super) page: PluginsPage,
    pub(super) wire: Rc<dyn PluginsWire>,
    pub(super) tokens: Tokens,
    pub(super) radius: f32,
    pub(super) marks: HashMap<String, Option<Arc<[u8]>>>,
    /// A long choice's open menu.
    pub(super) menu: super::dropdown::ChoiceMenu,
    focus: FocusHandle,
    pub probe: crate::g2::settings_pages::probe::Probe,
    /// How far the rows are scrolled up under the pane.
    pub scroll: f32,
    /// The icons the Icons page's preview strip drew in the latest frame, None where a built-in mark stood.
    #[cfg(test)]
    pub(super) previewed: Vec<Option<SharedString>>,
}

impl EventEmitter<Effect> for PluginsPane {}

impl PluginsPane {
    /// radius is the compositor's corner radius in pixels, the boards' --r.
    pub fn new(
        i18n: Arc<I18n>,
        wire: Rc<dyn PluginsWire>,
        tokens: Tokens,
        radius: f32,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut page = PluginsPage::new(i18n);
        page.start(wire.as_ref());
        let focus = cx.focus_handle();
        Self {
            editor: Editor::default(),
            input_focus: focus.clone(),
            input_enabled: true,
            input_typeface: crate::list::Typeface::omarchy_default(),
            page,
            wire,
            tokens,
            radius,
            marks: HashMap::new(),
            menu: Default::default(),
            focus,
            probe: Default::default(),
            scroll: 0.,
            #[cfg(test)]
            previewed: Vec::new(),
        }
    }

    pub fn page(&self) -> &PluginsPage {
        &self.page
    }

    /// Community marks read so far; a mark still loading or unreadable is not counted.
    pub fn loaded_marks(&self) -> usize {
        self.marks.values().filter(|m| m.is_some()).count()
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    pub fn set_tokens(&mut self, tokens: Tokens, radius: f32, cx: &mut Context<Self>) {
        self.tokens = tokens;
        self.radius = radius;
        cx.notify();
    }

    pub fn set_catalog(&mut self, i18n: Arc<I18n>, cx: &mut Context<Self>) {
        self.page.set_catalog(i18n);
        cx.notify();
    }

    /// One plugins or pluginop line from the backend.
    pub fn receive(&mut self, line: &str, cx: &mut Context<Self>) {
        let picked = self.picked();
        if self.page.receive(line) {
            self.sync_editor();
            self.load_marks(cx);
            self.received(picked);
            cx.notify();
        }
    }

    pub fn backend_failed(&mut self, cx: &mut Context<Self>) {
        self.page.failed();
        self.sync_editor();
        cx.notify();
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.page.start(self.wire.as_ref());
        cx.notify();
    }

    pub fn key(&mut self, key: Key, cx: &mut Context<Self>) {
        let title = self.page.title();
        let effect = self.page.key(key, self.wire.as_ref());
        self.sync_editor();
        self.keyed(&title);
        self.after(effect, cx);
    }

    pub(crate) fn pick_option(&mut self, index: usize, option: usize, cx: &mut Context<Self>) {
        self.page.pick_option(index, option, self.wire.as_ref());
        self.after(Effect::None, cx);
    }

    pub(super) fn after(&mut self, effect: Effect, cx: &mut Context<Self>) {
        let effect = match effect {
            Effect::None => self.page.take_effect(),
            effect => effect,
        };
        if effect != Effect::None {
            cx.emit(effect);
        }
        cx.notify();
    }

    pub(super) fn scale(&self) -> Scale {
        Scale::at(&self.input_typeface)
    }

    pub(super) fn px(&self, board: f32) -> gpui::Pixels {
        px(self.scale().of(board))
    }

    fn row(&self, index: usize, row: &Row, cursor: bool, cx: &mut Context<Self>) -> AnyRow {
        let t = self.tokens;
        let note = |text: &str, pad: &[f32], leading| {
            let mut d = div()
                .text_size(self.input_typeface.caption)
                .line_height(gpui::relative(leading))
                .text_color(t.muted)
                .pt(self.px(pad[0]))
                .pr(self.px(pad[1]))
                .pb(self.px(pad[2]));
            // A hint starts at the label column: after the mark column on a gutter page, at the rail otherwise.
            let left = pad.get(3).filter(|_| self.page.gutter()).unwrap_or(&pad[1]);
            d = d.pl(self.px(*left));
            self.probe
                .attach(d, format!("note:{index}"))
                .id(("st2-row", index))
                .child(SharedString::from(text.to_string()))
        };
        match row {
            Row::Group {
                label,
                switch,
                action,
                ..
            } => self.heading(label, *switch, action.as_deref(), index, cursor, cx),
            Row::Rule => div()
                .id(("st2-row", index))
                .mt(self.px(m::RULE_ABOVE))
                .h(self.px(m::RULE_BELOW))
                .border_t_1()
                .border_color(t.rule()),
            Row::Description { text } => note(text, &m::DESCRIPTION, 1.5),
            Row::Hint { text } => note(text, &m::HINT, 1.3).mt(-self.px(m::HINT_TUCK)),
            Row::Plugin {
                name,
                glyph,
                mark,
                on,
                failure,
                ..
            } => {
                // The row opens the plugin. Only its switch toggles it.
                let switch = toggle_target(self.switch(*on, index), name, *on, true, cursor)
                    .role(gpui::Role::Switch)
                    .on_click(cx.listener(move |pane, _, _, cx| {
                        cx.stop_propagation();
                        pane.page.toggle(index, pane.wire.as_ref());
                        cx.notify();
                    }));
                let line = self
                    .line(index)
                    .children(self.slot(glyph, m::MARK, mark))
                    .child(self.label(name, t.fg))
                    .children(failure.as_deref().map(|word| row_value(word, t.error)))
                    .child(switch)
                    .children(self.chevron());
                self.interactive(line, index, cursor, true, cx)
            }
            Row::Check {
                label,
                glyph,
                on,
                available,
                ..
            } => {
                let line = self
                    .control_line(index)
                    .children(self.slot(glyph, m::ROW_GLYPH, ""))
                    .child(self.label(label, t.fg))
                    .child(self.checkbox(*on, index));
                let line = toggle_target(line, label, *on, *available, cursor);
                self.interactive(line, index, cursor, *available, cx)
                    .when(!available, |row| row.opacity(m::DISABLED))
            }
            Row::Choice { .. } => self.choice_row(index, row, cursor, cx),
            Row::Number {
                label,
                value,
                min,
                max,
                unit,
                available,
                ..
            } => {
                let count = self.page.catalog().locale().format_count(*value);
                let shown = if unit.is_empty() {
                    count
                } else {
                    self.page
                        .catalog()
                        .tr_args("plugins.value.unit", &[&count, unit])
                };
                let line = self
                    .line(index)
                    .children(self.slot("", m::ROW_GLYPH, ""))
                    .child(self.label(label, t.fg))
                    .child(self.step_button(index, false, *available && value > min, cx))
                    .child(row_value(&shown, t.fg))
                    .child(self.step_button(index, true, *available && value < max, cx));
                self.interactive(line, index, cursor, *available, cx)
                    .when(!available, |row| row.opacity(m::DISABLED))
            }
            Row::Field {
                label,
                value,
                available,
                ..
            } => {
                // An empty field reads None at rest; its placeholder shows only in the Edit card.
                let (shown, ink) = if value.is_empty() {
                    (self.page.catalog().tr("plugins.value.none"), t.muted)
                } else {
                    (value.clone(), t.fg)
                };
                let line = self
                    .line(index)
                    .children(self.slot("", m::ROW_GLYPH, ""))
                    .child(self.label(label, t.fg))
                    .child(
                        self.probe
                            .attach(row_value(&shown, ink), format!("value:{index}")),
                    );
                self.interactive(line, index, cursor, *available, cx)
                    .when(!available, |row| row.opacity(m::DISABLED))
            }
            Row::Fact { text, value } => self
                .line(index)
                .children(self.slot("", m::ROW_GLYPH, ""))
                .child(
                    self.label(text, t.muted)
                        .when(!value.is_empty(), |label| label.flex_none().flex_shrink(1.)),
                )
                .when(!value.is_empty(), |line| {
                    line.child(
                        row_value(value, t.muted)
                            .flex_1()
                            .min_w_0()
                            .when(self.page.facts_right(), |value| value.text_right())
                            .text_ellipsis_middle(),
                    )
                }),
            Row::Action {
                id,
                label,
                glyph,
                value,
                chevron,
                available,
            } => {
                let ink = if id == UPDATE_ID { t.fg } else { t.muted };
                let line = self
                    .line(index)
                    .children(self.slot(glyph, m::ROW_GLYPH, ""))
                    .child(self.label(label, t.fg))
                    .when(!value.is_empty(), |line| line.child(row_value(value, ink)))
                    .when(*chevron, |line| line.children(self.action_chevron()));
                self.interactive(line, index, cursor, *available, cx)
                    .when(!available, |row| row.opacity(m::DISABLED))
            }
            Row::Favourite {
                label,
                glyph,
                error,
                available,
                ..
            } => {
                let line = self
                    .line(index)
                    .children(self.slot(glyph, m::ROW_GLYPH, ""))
                    .child(self.label(label, t.fg))
                    .when(!error.is_empty(), |line| {
                        line.child(row_value(error, t.error))
                    });
                self.interactive(line, index, cursor, *available, cx)
                    .when(!available, |row| row.opacity(m::DISABLED))
            }
        }
    }
}

type AnyRow = Stateful<Div>;

impl Render for PluginsPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_editor();
        self.settle_menu(window);
        self.laid_out(window, cx);
        let cursor = if window.is_window_active()
            && self.input_enabled
            && (self.focus.is_focused(window) || self.input_focus.is_focused(window))
            && *self.page.card() == Card::None
        {
            self.page.cursor()
        } else {
            None
        };
        let rows: Vec<Row> = self.page.rows().to_vec();
        let rest = self.tokens;
        let preview = self.preview_at().map(|at| (at, self.preview(window, cx)));
        let mut drawn: Vec<AnyRow> = rows
            .iter()
            .enumerate()
            .map(|(index, row)| {
                // The focused row's quiet inks lift against the keyboard wash, as Settings rows do.
                let focused = cursor == Some(index);
                self.tokens = if focused { rest.focused_row() } else { rest };
                self.row(index, row, focused, cx)
            })
            .collect();
        self.tokens = rest;
        // The Icons page's preview sits above its first setting; it is no row, so keys and reveals skip it.
        if let Some((at, strip)) = preview {
            drawn.insert(at, strip);
        }
        let rows = self.probe.attach(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(-self.scroll))
                .flex()
                .flex_col()
                .pb(self.px(PANE_FOOT))
                .children(drawn),
            "rows",
        );
        self.probe
            .attach(div(), "pane")
            .id("st2-plugins")
            .role(gpui::Role::Group)
            .size_full()
            .relative()
            .overflow_hidden()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .on_scroll(cx.listener(Self::wheel))
            .child(rows)
            .children(self.menu_overlay(cx))
    }
}
