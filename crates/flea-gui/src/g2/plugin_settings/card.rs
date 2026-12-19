//! The Add and Remove cards' bodies, drawn inside op1's dialog shell once it joins.
use super::mark::{metrics as m, tracked};
use super::page::{Card, Key};
use super::view::PluginsPane;
use crate::g2::settings_pages::input::Field;
use gpui::{div, prelude::*, px, Div, Entity, FontWeight, SharedString, Stateful};

impl PluginsPane {
    /// A click presses the button as its key would: Cancel as Escape, the card's action as Enter.
    fn button(
        &self,
        label: &str,
        (primary, available, destructive): (bool, bool, bool),
        (pane, key): (Entity<Self>, Key),
    ) -> Stateful<Div> {
        let t = self.tokens;
        let id = if key == Key::Escape {
            "plugins-card-cancel"
        } else {
            "plugins-card-action"
        };
        let button = div()
            .id(id)
            .debug_selector(move || id.into())
            .h(self.px(m::FIELD))
            .px(self.px(m::FIELD_PAD))
            .flex()
            .items_center()
            .text_size(self.input_typeface.body)
            .child(SharedString::from(label.to_string()));
        let state = flea::ui_logic_file_ops::card::ButtonState {
            primary,
            destructive,
            disabled: !available,
            ..Default::default()
        };
        let button = crate::controls::dialog_button(button, t.controls, self.radius, state);
        crate::accessibility::button(button, label.to_owned(), None, available).when(
            available,
            |button| {
                button
                    .on_click(move |_, _, cx| pane.update(cx, |pane, cx| pane.key(key.clone(), cx)))
            },
        )
    }

    // The one-line text field the Add and Edit cards draw around the shared editor.
    fn text_field(&self, pane: Entity<Self>, label: &str, active: bool) -> Div {
        let t = self.tokens;
        let field = div()
            .h(self.px(m::FIELD))
            .px(self.px(m::FIELD_PAD))
            .flex()
            .items_center()
            .text_size(self.input_typeface.body)
            .text_color(t.fg)
            .child(
                Field::mount(pane, &self.input_typeface, true)
                    .role(gpui::Role::TextInput)
                    .aria_label(label.to_owned())
                    .when(active, |field| field.aria_active_descendant()),
            );
        crate::controls::text_field(field, t.controls, self.radius, active)
    }

    // A muted caption under a field, the Add card's warning and the Edit card's hint.
    fn caption(&self, text: &str, ink: gpui::Hsla) -> Div {
        div()
            .text_size(self.input_typeface.caption)
            .line_height(gpui::relative(1.5))
            .text_color(ink)
            .child(SharedString::from(text.to_string()))
    }

    // Cancel as Escape and the card's action as Enter, right aligned under the body.
    fn buttons(&self, pane: Entity<Self>, action: &str, live: bool, destructive: bool) -> Div {
        let i18n = self.page.catalog();
        div()
            .flex()
            .justify_end()
            .items_center()
            .gap(self.px(m::GAP))
            .mt(self.px(m::BUTTONS_ABOVE))
            .child(self.button(
                &i18n.tr("plugins.add.cancel"),
                (false, true, false),
                (pane.clone(), Key::Escape),
            ))
            .child(self.button(action, (true, live, destructive), (pane, Key::Enter)))
    }

    // The card body inside op1's dialog shell: title row, hairline, its parts, then the buttons.
    pub(crate) fn card(&self, pane: gpui::Entity<Self>) -> Option<Div> {
        let t = self.tokens;
        let i18n = self.page.catalog();
        let (title, body, buttons): (String, Vec<Div>, Div) = match self.page.card() {
            Card::None => return None,
            Card::Add(card) => {
                let name = i18n.tr("plugins.add.field");
                let label = tracked(&name, self.scale().line(m::FIELD_TRACKING))
                    .text_size(self.input_typeface.caption)
                    .line_height(self.px(14.))
                    .text_color(t.muted)
                    .mb(self.px(m::FIELD_LABEL_GAP));
                let mut parts = vec![div().child(label).child(self.text_field(
                    pane.clone(),
                    &name,
                    !card.busy,
                ))];
                parts.push(self.caption(&i18n.tr("plugins.add.warning"), t.muted));
                if let Some(error) = &card.error {
                    parts.push(self.caption(error, t.error));
                }
                let buttons =
                    self.buttons(pane, &i18n.tr("plugins.add.confirm"), card.can_add(), false);
                (i18n.tr("plugins.add.title"), parts, buttons)
            }
            Card::Remove {
                name, busy, error, ..
            } => {
                let mut parts = vec![self.caption(&i18n.tr("plugins.remove.body"), t.muted)];
                if let Some(error) = error {
                    parts.push(self.caption(error, t.error));
                }
                let buttons = self.buttons(pane, &i18n.tr("plugins.remove.confirm"), !busy, true);
                (
                    i18n.tr_args("plugins.remove.title", &[name]),
                    parts,
                    buttons,
                )
            }
            Card::Edit {
                label,
                placeholder,
                busy,
                error,
                ..
            } => {
                let mut parts = vec![self.text_field(pane.clone(), label, !busy)];
                if !placeholder.is_empty() {
                    parts.push(self.caption(placeholder, t.muted));
                }
                if let Some(error) = error {
                    parts.push(self.caption(error, t.error));
                }
                let buttons = self.buttons(pane, &i18n.tr("dialogs.file.apply"), !busy, false);
                (label.clone(), parts, buttons)
            }
        };
        let header = div()
            .flex()
            .items_center()
            .gap(self.px(m::GAP))
            .text_size(self.px(m::CARD_TITLE))
            .font_weight(FontWeight::BOLD)
            .text_color(t.fg)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(SharedString::from(title.clone())),
            )
            .child(
                div()
                    .text_size(self.input_typeface.caption)
                    .font_weight(FontWeight::NORMAL)
                    .text_color(t.muted)
                    .child(SharedString::from(i18n.tr("plugins.card.esc"))),
            );
        Some(
            div().child(
                div()
                    .id("plugins-card")
                    .role(gpui::Role::Dialog)
                    .aria_label(title)
                    .flex_none()
                    .w(self.px(m::CARD_WIDTH))
                    .max_w(gpui::relative(1.))
                    .p(self.px(m::CARD_PAD))
                    .flex()
                    .flex_col()
                    .gap(self.px(m::CARD_GAP))
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.frame())
                    .rounded(px(self.radius))
                    .child(header)
                    .child(div().h(px(1.)).bg(t.rule()))
                    .children(body)
                    .child(buttons),
            ),
        )
    }
}
