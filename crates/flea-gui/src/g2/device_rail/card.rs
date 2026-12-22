//! The unlock card reserves one note line and lets longer refusals wrap above the buttons.
use super::ink::CardInk;
use super::mark::{Mark, DRIVE, EYE};
use super::probes::{observe, ButtonProbe, Probes};
use super::unlock::{Card, Part, Phase};
use super::words::say;
use crate::g2::file_ops::glyph::Tracked;
use crate::g2::status_feedback::caption::tracking_for;
use flea::i18n::I18n;
use flea::ui_logic_device_rail::unlock::{subtitle, title};
use gpui::{div, prelude::*, px, relative, App, ClickEvent, FontWeight, Hsla, Window};

/// The card's own width on the board, narrowed only by a narrow window.
pub const CARD_WIDTH: f32 = 448.;
const PAD: f32 = 16.;
const GAP: f32 = 12.;
const FIELD_H: f32 = 30.;
const NOTE_H: f32 = 16.;
/// The oracle dialog button's pointer washes in the label's ink, 8% hover and 14% press (v0.3.12 Buttons.js).
pub const WASH_HOVER: f32 = 0.08;
pub const WASH_PRESS: f32 = 0.14;

/// The words the card shows, built once per card change or language change, never in paint.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CardText {
    pub language: String,
    pub title: String,
    pub esc: String,
    pub subtitle: String,
    pub label: String,
    pub show_password: String,
    pub note: String,
    pub cancel: String,
    pub unlock: String,
}

impl CardText {
    pub fn of(card: &Card, catalog: &I18n) -> Self {
        let size = if card.size > 0 {
            catalog.locale().format_size(card.size)
        } else {
            String::new()
        };
        Self {
            language: catalog.language().into(),
            title: say(catalog, &title(&card.label)),
            esc: "esc".into(),
            subtitle: say(catalog, &subtitle(&card.label, &size, &card.crypto)),
            label: catalog.tr("device.unlock.passphrase"),
            show_password: catalog.tr("card.show_password"),
            note: card
                .note
                .as_ref()
                .map(|(n, _)| say(catalog, n))
                .unwrap_or_default(),
            cancel: catalog.tr("device.unlock.cancel"),
            unlock: catalog.tr("device.unlock.button"),
        }
    }
}

/// Every size above is the board's at its 14 px body; the card multiplies by the live body over 14, as the other dialog cards do (#310).
pub const BOARD_BODY: f32 = 14.;

/// The card's width: the board width grown with the text size, narrowed only by a narrow window.
pub fn width(scale: f32, window_width: f32) -> f32 {
    (CARD_WIDTH * scale)
        .ceil()
        .min((window_width - 2. * GAP).max(0.))
}

/// The card element for a card state and its words; scale is the live body over BOARD_BODY.
pub fn card(
    card: &Card,
    text: &CardText,
    ink: &CardInk,
    window_width: f32,
    scale: f32,
    press: Press,
) -> impl IntoElement + use<> {
    card_with_input(card, text, ink, window_width, scale, press, None)
}

/// What only the mounted view supplies: the text input while typing, and the probes unlockState reads.
pub(super) struct Mounted<'a> {
    pub input: Option<(gpui::Entity<super::view::UnlockView>, crate::list::Typeface)>,
    pub probes: &'a Probes,
    pub active: bool,
}

pub(super) fn card_with_input(
    card: &Card,
    text: &CardText,
    ink: &CardInk,
    window_width: f32,
    scale: f32,
    press: Press,
    mounted: Option<Mounted<'_>>,
) -> impl IntoElement + use<> {
    let (input, probes, active) = match mounted {
        Some(Mounted {
            input,
            probes,
            active,
        }) => (input, Some(probes), active),
        None => (None, None, true),
    };
    let focused = |part| active && card.focus == Some(part);
    let k = move |v: f32| px(v * scale);
    let note_error = card.note.as_ref().is_some_and(|(_, e)| *e);
    let unlocking = card.phase == Phase::Unlocking;
    let caption = if unlocking {
        ink.controls.disabled_ink
    } else {
        ink.muted
    };
    let field_focused = focused(Part::Field) && !unlocking;
    let available = card.unlock_available();
    let dots: String = "\u{2022}".repeat(card.field.dots());
    let probe = |pick: fn(&Probes) -> ButtonProbe| probes.map(pick);
    observe(div(), probes.map(|p| p.card.clone()))
        .id("g2-pl1-unlock-card")
        .role(gpui::Role::Dialog)
        .aria_label(text.title.clone())
        .flex()
        .flex_col()
        .flex_none()
        .w(px(width(scale, window_width)))
        .p(k(PAD))
        .gap(k(GAP))
        .bg(ink.surface)
        .border_1()
        .border_color(ink.frame)
        .rounded(px(ink.radius))
        .text_color(ink.foreground)
        // The board's 1.2 line, as the archive cards set it; GPUI's own default stands the title and drive line taller.
        .line_height(relative(1.2))
        .child(
            div()
                .flex()
                .items_center()
                .gap(k(9.))
                .font_weight(FontWeight::BOLD)
                .text_size(k(16.))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(text.title.clone()),
                )
                .child(
                    div()
                        .ml_auto()
                        .font_weight(FontWeight::NORMAL)
                        .text_size(k(12.))
                        .text_color(ink.muted)
                        .child(text.esc.clone()),
                ),
        )
        .child(div().h(px(1.)).bg(ink.rule))
        .child(
            div()
                .flex()
                .items_center()
                .gap(k(9.))
                .text_size(k(14.))
                .child(Mark::new(DRIVE, 19. * scale, ink.foreground))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(text.subtitle.clone()),
                ),
        )
        .child(
            div()
                .mt(k(4.))
                .child(
                    div()
                        .text_size(k(12.))
                        .line_height(k(14.))
                        .mb(k(5.))
                        .text_color(caption)
                        .child(Tracked {
                            text: crate::g2::status_feedback::caption::heading_for(
                                &text.label,
                                &text.language,
                            )
                            .into(),
                            size: 12. * scale,
                            line: 14. * scale,
                            track: tracking_for(&text.language) * scale,
                            ink: caption,
                        }),
                )
                .child(
                    crate::controls::text_field(
                        div()
                            .h(k(FIELD_H).max(px(crate::controls::HIT_MIN + 2.)))
                            .flex()
                            .items_center()
                            .gap(k(8.))
                            .px(k(9.) + px(1.))
                            .py(px(1.))
                            .text_size(k(14.))
                            .debug_selector(|| "unlock-password-field".into()),
                        ink.controls,
                        ink.radius,
                        field_focused,
                    )
                    .when(card.field.error, |field| {
                        field.bg(if field_focused {
                            ink.controls.field_error_focus
                        } else {
                            ink.controls.field_error
                        })
                    })
                    .when(input.is_none() && !dots.is_empty(), |d| d.child(dots))
                    .when(input.is_none() && field_focused, |d| {
                        let tuck = if card.field.dots() > 0 { -7. } else { 0. };
                        d.child(div().w(px(1.)).h(k(16.)).ml(k(tuck)).bg(ink.foreground))
                    })
                    .children(input.map(|(view, face)| {
                        crate::g2::file_ops::field::mount_named(
                            view,
                            div().flex_1().min_w_0().h_full(),
                            &face,
                            Some((text.label.clone(), field_focused)),
                        )
                    }))
                    .child(div().flex_1().when(!unlocking, |d| d.w(px(0.)).flex_none()))
                    .child(observe(
                        crate::controls::password_eye(
                            "unlock-eye",
                            text.show_password.clone(),
                            k(crate::controls::HIT_MIN),
                            ink.controls,
                            ink.radius,
                            focused(Part::Eye),
                            !unlocking,
                        )
                        .child(Mark::new(
                            EYE,
                            16. * scale,
                            ink.eye(field_focused, focused(Part::Eye), unlocking),
                        )),
                        probes.map(|p| p.eye.clone()),
                    )),
                ),
        )
        .child(
            div()
                .id("g2-pl1-unlock-note")
                .debug_selector(|| "g2-pl1-unlock-note".into())
                .mt(k(-2.))
                .min_h(k(NOTE_H))
                .max_h(k(3. * NOTE_H))
                .line_height(k(NOTE_H))
                .text_size(k(12.))
                .overflow_y_scroll()
                .text_color(if note_error { ink.error } else { ink.muted })
                .child(text.note.clone()),
        )
        .child(
            div()
                .mt(k(10.))
                .flex()
                .justify_end()
                .items_center()
                .gap(k(9.))
                .child(button(
                    "g2-pl1-cancel",
                    &text.cancel,
                    false,
                    true,
                    focused(Part::Cancel),
                    Look { ink, scale },
                    Act {
                        click: press.cancel,
                        probe: probe(|p| p.cancel.clone()),
                    },
                ))
                .child(button(
                    "g2-pl1-unlock",
                    &text.unlock,
                    true,
                    available,
                    focused(Part::Unlock),
                    Look { ink, scale },
                    Act {
                        click: press.unlock,
                        probe: probe(|p| p.unlock.clone()),
                    },
                )),
        )
}

/// What a click on each button does, handed in by the view that owns the card.
pub struct Press {
    pub cancel: Click,
    pub unlock: Click,
}

pub type Click = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// A button's two fills: the frame's resting wash, and the pointer wash laid inside the frame over it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ButtonWash {
    pub rest: Option<Hsla>,
    pub hover: Option<Hsla>,
    pub press: Option<Hsla>,
}

/// The oracle recipe: a primary rests on the accent wash, and hover or press adds ink over it, never in its place.
pub fn button_wash(primary: bool, enabled: bool, ink: &CardInk) -> ButtonWash {
    ButtonWash {
        rest: (primary && enabled).then_some(ink.wash),
        hover: enabled.then(|| ink.foreground.opacity(WASH_HOVER)),
        press: enabled.then(|| ink.foreground.opacity(WASH_PRESS)),
    }
}

/// The card's ink and its text-size scale, which every button shares.
#[derive(Clone, Copy)]
struct Look<'a> {
    ink: &'a CardInk,
    scale: f32,
}

/// A button's click and, in the mounted view, where it paints and what the pointer holds on it.
struct Act {
    click: Click,
    probe: Option<ButtonProbe>,
}

/// Shared dialog chrome with the unlock card's pointer and geometry probes.
fn button(
    id: &'static str,
    label: &str,
    primary: bool,
    enabled: bool,
    focused: bool,
    look: Look,
    act: Act,
) -> impl IntoElement + use<> {
    let Look { ink, scale } = look;
    let Act { click, probe } = act;
    let k = move |v: f32| px(v * scale);
    let hovered = probe.as_ref().is_some_and(|probe| probe.hovered.get());
    let pressed = hovered && probe.as_ref().is_some_and(|probe| probe.pressed.get());
    let state = flea::ui_logic_file_ops::card::ButtonState {
        primary,
        focused,
        disabled: !enabled,
        hovered,
        pressed,
        ..Default::default()
    };
    let painted = probe.as_ref().map(|probe| probe.painted.clone());
    let base = observe(div(), painted)
        .id(id)
        .h(px(crate::controls::button_height(14. * scale)))
        .px(px(crate::controls::button_pad(scale)))
        .flex()
        .items_center()
        .text_size(k(14.))
        .whitespace_nowrap()
        .child(crate::controls::center_control_label(
            div().child(label.to_owned()),
            k(14.),
        ));
    let base = if probe.is_some() {
        let paint = crate::controls::button_paint(ink.controls, state);
        crate::controls::button_fill(base, ink.radius, state, &paint)
    } else {
        crate::controls::dialog_button(base, ink.controls, ink.radius, state)
    };
    let base = crate::accessibility::button(base, label.to_owned(), None, enabled)
        .when(focused && enabled, |base| base.aria_active_descendant());
    base.when(enabled, |base| {
        base.when_some(probe, |base, probe| probe.track(base))
            .on_click(move |event, window, cx| click(event, window, cx))
    })
}
