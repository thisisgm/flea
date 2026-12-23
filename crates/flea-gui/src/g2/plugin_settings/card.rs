//! The Add and Remove cards' bodies, drawn inside op1's dialog shell once it joins.
use super::mark::{metrics as m, tracked};
use super::page::{Card, FormStop, Key, RemoveStop};
use super::view::PluginsPane;
use crate::g2::settings_pages::input::Field;
use flea::ui_logic_file_ops::card::ButtonState;
use gpui::{div, prelude::*, px, Div, Entity, FontWeight, SharedString, Stateful};

impl PluginsPane {
    /// A click activates the button it hits, regardless of the keyboard stop.
    fn button(
        &self,
        label: &str,
        state: ButtonState,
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
            .h(px(crate::controls::button_height(
                self.input_typeface.body.into(),
            )))
            .min_w(px(crate::controls::HIT_MIN))
            .px(px(crate::controls::button_pad(
                f32::from(self.input_typeface.body) / 14.,
            )))
            .flex()
            .items_center()
            .text_size(self.input_typeface.body)
            .child(
                crate::controls::center_control_label(div(), self.input_typeface.body)
                    .child(SharedString::from(label.to_string())),
            );
        let available = !state.disabled;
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
    fn text_field(
        &self,
        pane: Entity<Self>,
        label: &str,
        active: bool,
        window: &gpui::Window,
    ) -> Div {
        let t = self.tokens;
        let field = div()
            .debug_selector(|| "plugins-card-field".into())
            .h(self.px(m::FIELD).max(px(crate::controls::HIT_MIN)))
            .min_w(px(crate::controls::HIT_MIN))
            .px(self.px(m::FIELD_PAD))
            .flex()
            .items_center()
            .text_size(self.input_typeface.body)
            .text_color(t.fg)
            .child(Field::mount(
                pane,
                self,
                &self.input_typeface,
                true,
                window,
                Some(label),
            ));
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
    fn buttons(
        &self,
        pane: Entity<Self>,
        action: &str,
        live: bool,
        destructive: bool,
        focus: Option<FormStop>,
    ) -> Div {
        let i18n = self.page.catalog();
        div()
            .flex()
            .justify_end()
            .items_center()
            .gap(self.px(m::GAP))
            .mt(self.px(m::BUTTONS_ABOVE))
            .child(self.button(
                &i18n.tr("plugins.add.cancel"),
                ButtonState {
                    focused: focus == Some(FormStop::Cancel),
                    disabled: destructive && !live,
                    ..Default::default()
                },
                (pane.clone(), Key::Escape),
            ))
            .child(self.button(
                action,
                ButtonState {
                    primary: !destructive,
                    destructive,
                    focused: focus == Some(FormStop::Action),
                    disabled: !live,
                    ..Default::default()
                },
                (
                    pane,
                    if destructive {
                        Key::ConfirmRemove
                    } else {
                        Key::ConfirmForm
                    },
                ),
            ))
    }

    // Settings draws the card beside the pane. Keep the focused container above
    // the editor in the accessibility tree, with just one owner of this handle.
    pub(super) fn card_owns_focus(&self) -> bool {
        self.input_enabled
            && self.input_focus != *self.focus_handle()
            && !matches!(self.page.card(), Card::None)
    }

    // The card body inside op1's dialog shell: title row, hairline, its parts, then the buttons.
    pub(crate) fn card(&self, pane: gpui::Entity<Self>, window: &gpui::Window) -> Option<Div> {
        let t = self.tokens;
        let i18n = self.page.catalog();
        let window_active = window.is_window_active();
        let focus = window_active.then(|| self.page.form_focus());
        let (title, description, body, buttons): (String, String, Vec<Div>, Div) =
            match self.page.card() {
                Card::None => return None,
                Card::Add(card) => {
                    let name = i18n.tr("plugins.add.field");
                    let warning = i18n.tr("plugins.add.warning");
                    let label =
                        tracked(&name, i18n.language(), self.scale().line(m::FIELD_TRACKING))
                            .text_size(self.input_typeface.caption)
                            .line_height(self.px(14.))
                            .text_color(t.muted)
                            .mb(self.px(m::FIELD_LABEL_GAP));
                    let mut parts = vec![div().child(label).child(self.text_field(
                        pane.clone(),
                        &name,
                        focus == Some(FormStop::Field),
                        window,
                    ))];
                    parts.push(self.caption(&warning, t.muted));
                    if let Some(error) = &card.error {
                        parts.push(self.caption(error, t.error));
                    }
                    let description = crate::accessibility::join_parts([
                        warning.as_str(),
                        card.error.as_deref().unwrap_or(""),
                    ]);
                    let buttons = self.buttons(
                        pane,
                        &i18n.tr("plugins.add.confirm"),
                        self.page.form_action_enabled(),
                        false,
                        focus,
                    );
                    (i18n.tr("plugins.add.title"), description, parts, buttons)
                }
                Card::Remove {
                    name,
                    stop,
                    busy,
                    error,
                    ..
                } => {
                    let body_text = i18n.tr("plugins.remove.body");
                    let mut parts = vec![self.caption(&body_text, t.muted)];
                    if let Some(error) = error {
                        parts.push(self.caption(error, t.error));
                    }
                    let description = crate::accessibility::join_parts([
                        body_text.as_str(),
                        error.as_deref().unwrap_or(""),
                    ]);
                    let buttons = self.buttons(
                        pane,
                        &i18n.tr("plugins.remove.confirm"),
                        !busy,
                        true,
                        (window_active && !busy).then_some(match stop {
                            RemoveStop::Cancel => FormStop::Cancel,
                            RemoveStop::Remove => FormStop::Action,
                        }),
                    );
                    (
                        i18n.tr_args("plugins.remove.title", &[name]),
                        description,
                        parts,
                        buttons,
                    )
                }
                Card::Edit {
                    label,
                    placeholder,
                    error,
                    ..
                } => {
                    let mut parts = vec![self.text_field(
                        pane.clone(),
                        label,
                        focus == Some(FormStop::Field),
                        window,
                    )];
                    if !placeholder.is_empty() {
                        parts.push(self.caption(placeholder, t.muted));
                    }
                    if let Some(error) = error {
                        parts.push(self.caption(error, t.error));
                    }
                    let description = crate::accessibility::join_parts([
                        placeholder.as_str(),
                        error.as_deref().unwrap_or(""),
                    ]);
                    let buttons = self.buttons(
                        pane,
                        &i18n.tr("dialogs.file.apply"),
                        self.page.form_action_enabled(),
                        false,
                        focus,
                    );
                    (label.clone(), description, parts, buttons)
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
                crate::accessibility::dialog(
                    div()
                        .id("plugins-card")
                        .debug_selector(|| "plugins-card".into())
                        .when(self.card_owns_focus(), |card| {
                            card.track_focus(self.focus_handle())
                        }),
                    title,
                    description,
                )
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
