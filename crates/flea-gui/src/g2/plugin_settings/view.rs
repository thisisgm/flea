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
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

mod choice;
mod fit;
mod heading;
mod parts;
mod preview;
mod rows;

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
    pub(super) overflow_choices: HashSet<usize>,
    pub(super) stacked_rows: HashSet<usize>,
    pub(super) stacked_headings: HashSet<usize>,
    pub(super) bounded_choice_text: HashMap<usize, (Option<String>, Option<String>, usize)>,
    pub(super) last_inner_w: f32,
    pub(super) caption_space_w: f32,
    pub(super) heading_space_w: f32,
    pub(crate) pane_width: Option<f32>,
    focus: FocusHandle,
    pub probe: crate::g2::settings_pages::probe::Probe,
    /// How far the rows are scrolled up under the pane.
    pub scroll: f32,
    /// Deferred keyboard-pick reveal consumed after prepaint if a backend reply grew the focused row.
    pub(super) pending_reveal: Option<usize>,
    /// Armed on deliberate keyboard navigation or pick; cleared on wheel input until a fresh navigation or pick.
    pub(super) follow_cursor: bool,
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
            overflow_choices: HashSet::new(),
            stacked_rows: HashSet::new(),
            stacked_headings: HashSet::new(),
            bounded_choice_text: HashMap::new(),
            last_inner_w: 0.,
            caption_space_w: 0.,
            heading_space_w: 0.,
            pane_width: None,
            focus,
            probe: Default::default(),
            scroll: 0.,
            pending_reveal: None,
            follow_cursor: true,
            #[cfg(test)]
            previewed: Vec::new(),
        }
    }

    pub fn page(&self) -> &PluginsPage {
        &self.page
    }

    /// Community marks read so far; a mark still loading or unreadable is not counted.
    #[cfg(test)]
    pub(crate) fn button_theme(&self) -> (crate::controls::Colors, f32) {
        (self.tokens.controls, self.radius)
    }

    pub fn loaded_marks(&self) -> usize {
        self.marks
            .values()
            .flatten()
            .filter(|mark| !mark.is_empty())
            .count()
    }

    /// The mark of the plugin whose page is open, for the Settings head; the installed list has none of its own.
    pub(crate) fn head_mark(&self, size: f32, ink: gpui::Hsla) -> Option<super::mark::Mark> {
        let plugin = self.page.open_plugin()?;
        self.plugin_mark(&plugin.manifest.glyph, &plugin.mark_path, size, ink)
    }

    /// The head's back button: the open page gives way to the installed list, as Escape does on its rows.
    pub(crate) fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page.open_plugin().is_none() || *self.page.card() != Card::None {
            return;
        }
        self.menu.dismiss();
        self.key(Key::Escape, cx);
        window.focus(&self.focus, cx);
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
        let was_listing = *self.page.card() == Card::None;
        let before_cursor = self.page.cursor();
        let before_next = self.page.next;
        let listing_step = matches!(key, Key::Up | Key::Down);
        let adjustable = matches!(key, Key::Left | Key::Right)
            && before_cursor
                .and_then(|i| self.page.rows().get(i))
                .is_some_and(|row| {
                    matches!(
                        row,
                        Row::Choice {
                            available: true,
                            ..
                        } | Row::Number {
                            available: true,
                            ..
                        }
                    )
                });
        let effect = match self.page.key(key, self.wire.as_ref()) {
            Effect::None => self.page.take_effect(),
            effect => effect,
        };
        self.sync_editor();
        let acted = !was_listing
            || listing_step
            || adjustable
            || self.page.cursor() != before_cursor
            || self.page.title() != title
            || *self.page.card() != Card::None
            || self.page.next != before_next
            || effect != Effect::None;
        if acted {
            self.keyed(&title);
        }
        self.after(effect, cx);
    }

    pub(crate) fn pick_option(&mut self, index: usize, option: usize, cx: &mut Context<Self>) {
        self.follow_cursor = true;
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
}

type AnyRow = Stateful<Div>;

impl Render for PluginsPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_editor();
        self.measure_choice_fit(window);
        self.settle_menu(window, cx);
        self.laid_out(window, cx);
        let cursor = if window.is_window_active()
            && self.input_enabled
            && (self.focus.is_focused(window) || self.input_focus.is_focused(window))
            && *self.page.card() == Card::None
            && !self.menu_shows()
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
            .font_family(self.input_typeface.font.family.clone())
            .size_full()
            .relative()
            .overflow_hidden()
            .when(!self.card_owns_focus(), |pane| {
                pane.track_focus(&self.focus)
            })
            .on_key_down(cx.listener(Self::on_key))
            .on_scroll(cx.listener(Self::wheel))
            .child(rows)
            .children(self.menu_overlay(cx))
    }
}
