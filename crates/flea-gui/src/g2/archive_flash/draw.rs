//! The stand-in frame: the card, its title, its controls and its buttons, drawn to the boards.
use super::cards::*;
use crate::g2::open_with_properties::shell::{card_heading, glyph};
use crate::g2::status_feedback::caption::Tracked;
use crate::list::{Palette, Typeface};
use gpui::{
    canvas, div, prelude::*, px, relative, AnyElement, App, Bounds, Div, FontWeight, MouseButton,
    Pixels, Window,
};
use std::{cell::Cell, rc::Rc};

/// Where a secret field's eye painted, for the pointer and archiveCardsState's eye centre.
pub type EyeProbe = Rc<Cell<Option<Bounds<Pixels>>>>;

/// A click on an enabled control reports what it landed on, as that control's key would answer.
pub type CardPress = Rc<dyn Fn(&Hit, &mut Window, &mut App)>;

/// The open card's eye probes, handed to its secret fields in body order, and the next field's place.
pub(super) struct Eyes<'a> {
    probes: &'a [EyeProbe],
    at: usize,
    field: usize,
}

impl Eyes<'_> {
    fn next(&mut self) -> Option<(usize, EyeProbe)> {
        let at = self.at;
        self.at += 1;
        self.probes.get(at).map(|probe| (at, probe.clone()))
    }

    fn next_field(&mut self) -> usize {
        self.field += 1;
        self.field - 1
    }
}

/// Draws a card centred with no scrim, until op1's shell replaces it.
pub struct StandIn;

impl Draw<'_> {
    pub(super) fn px(&self, board: f32) -> Pixels {
        px(board * self.s)
    }

    pub(super) fn text(&self, size: f32) -> Div {
        div().text_size(self.px(size)).whitespace_nowrap()
    }

    pub(super) fn hairline(&self) -> Div {
        div().h(px(1.)).flex_none().bg(self.t.rule)
    }

    pub(super) fn label(&self, text: &str) -> Div {
        self.text(CAPTION)
            .line_height(self.px(LABEL_LINE))
            .mb(self.px(LABEL_GAP))
            .text_color(self.t.controls.muted)
            .child(Tracked::caption(
                text,
                self.language,
                self.typeface.font.clone(),
                self.px(CAPTION),
                self.px(LABEL_LINE),
                self.t.controls.muted,
            ))
    }

    /// The eye glyph, recording its painted bounds into the probe when one is given.
    fn eye(&self, field: &Field, probe: Option<(usize, EyeProbe)>) -> gpui::Stateful<Div> {
        // DialogField's eye takes its own press, so holding it never moves the caret or the focus.
        let eye = crate::controls::password_eye(
            ("archive-eye", probe.as_ref().map_or(0, |(at, _)| *at)),
            format!("archive-eye:{}", probe.as_ref().map_or(0, |(at, _)| *at)),
            field.eye_label.clone(),
            self.px(crate::controls::HIT_MIN),
            self.t.controls,
            self.r,
            field.eye_focused,
            self.press.is_some(),
        )
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(glyph(
            Glyph::Eye,
            super::cards::EYE * self.s,
            crate::controls::password_eye_ink(
                self.t.controls,
                self.t.controls.control_ink,
                field.eye_focused && self.press.is_some(),
            ),
        ));
        match probe {
            Some((at, probe)) => eye.debug_selector(move || format!("op2-eye-{at}")).child(
                canvas(
                    |_, _, _| {},
                    move |painted, _, window, _| {
                        probe.set(Some(painted.intersect(&window.content_mask().bounds)))
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            ),
            None => eye,
        }
    }

    /// The field at this place among the card's fields; a press on it while unfocused takes the keys, as Tab to it does.
    fn field(&self, field: &Field, at: usize, probe: Option<(usize, EyeProbe)>) -> Div {
        let t = self.t;
        let centered =
            |text| crate::controls::center_control_label(div(), self.typeface.body).child(text);
        let caret = || div().w(px(1.)).h(self.px(CARET)).flex_none().bg(t.fg);
        let height = crate::controls::button_height(f32::from(self.px(BOARD_BODY)));
        let height = height.max(crate::controls::HIT_MIN + 2.);
        let mut line = div()
            .debug_selector(move || format!("op2-field-{at}"))
            .h(px(height))
            .flex()
            .items_center()
            .gap(self.px(FIELD_GAP))
            .px(self.px(FIELD_PAD) + px(1.))
            .py(px(1.))
            .text_color(t.fg)
            .whitespace_nowrap();
        line = crate::controls::text_field(line, t.controls, self.r, field.focused).when(
            field.error,
            |line| {
                line.bg(if field.focused {
                    t.controls.field_error_focus
                } else {
                    t.controls.field_error
                })
            },
        );
        let label = field.label.as_deref().unwrap_or(&field.placeholder);
        if let Some(input) = &field.input {
            line = line.child(crate::g2::file_ops::field::mount_centered(
                input.clone(),
                crate::g2::file_ops::field::slot_with_lift(
                    &field.value,
                    &field.placeholder,
                    t.controls.control_ink,
                    crate::controls::control_label_lift(self.typeface.body),
                ),
                self.typeface,
                Some((label.to_owned(), field.focused)),
            ));
            if field.eye {
                line = line.child(self.eye(field, probe));
            }
            return match &field.label {
                Some(name) => div().flex().flex_col().child(self.label(name)).child(line),
                None => line,
            };
        }
        line = line.child(crate::controls::input_label(
            ("op2-text-input", at),
            label.to_owned(),
            field.focused,
        ));
        if let Some(press) = self.press.clone().filter(|_| !field.focused) {
            line = line.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                press(&Hit::Field(at), window, cx)
            });
        }
        let drawn = field.drawn();
        // The text takes the free width, so the eye sits at the right edge whatever the field holds.
        let mut text = div()
            .flex()
            .flex_1()
            .items_center()
            .min_w_0()
            .overflow_hidden();
        if drawn.is_empty() {
            if field.focused {
                text = text.child(caret());
            }
            if !field.placeholder.is_empty() {
                text = text.child(
                    div()
                        .ml(px(1.))
                        .text_color(t.controls.control_ink)
                        .child(centered(field.placeholder.clone())),
                );
            }
        } else {
            text = text.child(centered(drawn));
            if field.focused {
                text = text.child(caret());
            }
        }
        line = line.child(crate::locale_geometry::unmirrored(text));
        if field.eye {
            line = line.child(self.eye(field, probe));
        }
        match &field.label {
            Some(name) => div().flex().flex_col().child(self.label(name)).child(line),
            None => line,
        }
    }

    pub(super) fn block(&self, block: &Block, eyes: &mut Eyes) -> AnyElement {
        match block {
            Block::Chips(chips) => self.chips(chips).into_any_element(),
            Block::Field(field) => {
                let at = eyes.next_field();
                let probe = (field.secret && field.eye).then(|| eyes.next()).flatten();
                self.field(field, at, probe).into_any_element()
            }
            Block::CheckLine(check) => self.checkline(check).into_any_element(),
            Block::Note { text, ink } => {
                if text.is_empty() {
                    div().into_any_element()
                } else {
                    self.text(CAPTION)
                        .text_color(self.t.ink(*ink))
                        .child(text.clone())
                        .into_any_element()
                }
            }
        }
    }

    fn button(&self, button: &Button, at: usize) -> gpui::Stateful<Div> {
        let base = self
            .text(BOARD_BODY)
            .debug_selector(|| format!("op2-button-{at}"))
            .id(("op2-button", at))
            .h(px(crate::controls::button_height(f32::from(
                self.px(BOARD_BODY),
            ))))
            .px(px(crate::controls::button_pad(self.s)))
            .flex()
            .items_center()
            .map(|base| crate::controls::center_control_label(base, self.px(BOARD_BODY)))
            .child(button.label.clone());
        let state = flea::ui_logic_file_ops::card::ButtonState {
            primary: button.primary,
            focused: button.focused,
            disabled: !button.available || !button.enabled,
            ..Default::default()
        };
        let base = crate::controls::dialog_button(base, self.t.controls, self.r, state);
        crate::accessibility::button(base, button.label.clone(), None, !state.disabled)
            .when(state.focused && !state.disabled, |base| {
                base.aria_active_descendant()
            })
    }
}

/// The card's width in the window: the board width grown with the body size, held inside the room less the shell's gap.
pub fn scaled(board: f32, body: f32, room: f32) -> f32 {
    (board * body / BOARD_BODY)
        .ceil()
        .min((room - 2. * GAP).floor())
        .max(0.)
}

impl super::cards::DialogShell for StandIn {
    fn present(
        &self,
        card: &Card,
        palette: &Palette,
        typeface: &Typeface,
        room: f32,
        radius: f32,
    ) -> AnyElement {
        self.present_probed(card, palette, typeface, room, radius, &[], None, false)
    }
}

impl StandIn {
    /// The card with each secret field's eye bounds recorded into its probe, in body order, and live buttons when pressable.
    #[allow(clippy::too_many_arguments)]
    pub fn present_probed(
        &self,
        card: &Card,
        palette: &Palette,
        typeface: &Typeface,
        room: f32,
        radius: f32,
        probes: &[EyeProbe],
        press: Option<CardPress>,
        hover: bool,
    ) -> AnyElement {
        let s = f32::from(typeface.body) / BOARD_BODY;
        let draw = Draw {
            language: &card.language,
            t: Tokens {
                surface: palette.surface,
                ..Tokens::of(palette)
            },
            s,
            metrics: crate::list::Metrics::for_typeface(typeface),
            typeface,
            hover,
            r: radius,
            press: press.clone(),
        };
        let t = draw.t;
        let head = card_heading(
            &card.title,
            &card.esc,
            draw.text(TITLE)
                .font_weight(FontWeight::BOLD)
                .text_color(t.fg),
            draw.text(CAPTION)
                .font_weight(FontWeight::NORMAL)
                .text_color(t.controls.muted),
            draw.px(ROW_GAP),
        );
        let mut frame = div()
            .debug_selector(|| "op2-card".into())
            .w(px(scaled(card.width, f32::from(typeface.body), room)))
            .flex()
            .flex_col()
            .gap(draw.px(GAP))
            .p(draw.px(PAD))
            .bg(t.surface)
            .border_1()
            .border_color(t.muted_frame)
            .rounded(draw.px(draw.r))
            .font_family(draw.typeface.font.family.clone())
            .text_size(draw.px(BOARD_BODY))
            .line_height(relative(1.2))
            // A press on the card is the card's; only a press on the scrim around it answers as Cancel.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(head)
            .child(draw.hairline());
        frame = draw.body(
            card,
            frame,
            &mut Eyes {
                probes,
                at: 0,
                field: 0,
            },
        );
        let mut buttons = div()
            .mt(draw.px(ABOVE_BUTTONS))
            .flex()
            .justify_end()
            .items_center()
            .gap(draw.px(ROW_GAP));
        for (at, button) in card.buttons.iter().enumerate() {
            let press = press.clone().filter(|_| button.enabled);
            buttons = buttons.child(draw.button(button, at).when_some(press, |drawn, press| {
                drawn.on_click(move |_, window, cx| press(&Hit::Button(at), window, cx))
            }));
        }
        let description =
            crate::accessibility::join_parts(card.body.iter().filter_map(|block| match block {
                Block::Note { text, .. } => Some(text.as_str()),
                _ => None,
            }));
        div()
            .debug_selector(|| format!("op2-radius-{}", draw.r))
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(
                crate::accessibility::dialog(
                    frame.id("op2-dialog"),
                    card.title.clone(),
                    description,
                )
                .child(buttons),
            )
            .into_any_element()
    }
}
