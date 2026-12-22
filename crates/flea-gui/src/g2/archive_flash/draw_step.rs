//! The Flash step action and its pointer press wash.
use super::cards::*;
use super::draw::StandIn;
use super::draw_flash::FlashTaps;
use super::draw_press::PressButton;
use super::flash::{
    PressAnim, StepAction, StepRow, View, SEL_STEP_CANCEL, SEL_STEP_END, SEL_STEP_FLASH,
    SEL_STEP_FRAME, SEL_STEP_WASH_HOVER, SEL_STEP_WASH_PRESS,
};
use flea::i18n::I18n;
#[cfg(test)]
use gpui::Hsla;
use gpui::{div, prelude::*, px, AnyElement, IntoElement};

#[cfg(test)]
/// The DialogButton frame role for the step action, shared by the draw code and the tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ActionFrame {
    Accent,
    Foreground,
    Muted,
}

#[cfg(test)]
thread_local! {
    /// The text ink the step action's label resolved to when it last painted, as gpui cascades it.
    pub(super) static LABEL_INK: std::cell::Cell<Option<Hsla>> = const { std::cell::Cell::new(None) };
}

/// The step action's per-frame inputs: the view, the press clock.
pub(super) struct ActionIn<'a> {
    pub view: &'a View,
    pub i18n: &'a I18n,
    pub taps: &'a FlashTaps,
    pub press: &'a PressAnim,
}

impl StandIn {
    /// The step action's availability, mirroring DialogButton.qml: only an available button activates.
    pub(super) fn action_available(step: &StepRow, action: StepAction) -> bool {
        match action {
            StepAction::Flash => step.live,
            StepAction::Cancel => step.cancel_live,
            StepAction::End => !step.end_primary || step.live,
            StepAction::Hidden => false,
        }
    }

    /// The dialog's own primary: Flash, and the Flash again end; Cancel and Eject stay secondary.
    pub(super) fn action_primary(step: &StepRow, action: StepAction) -> bool {
        match action {
            StepAction::Flash => true,
            StepAction::End => step.end_primary,
            StepAction::Cancel | StepAction::Hidden => false,
        }
    }

    /// The DialogButton frame: the focus frame while focused and available, else the accent frame while primary and available, else muted.
    #[cfg(test)]
    pub(super) fn action_frame(step: &StepRow, action: StepAction, focused: bool) -> ActionFrame {
        if step.cursor && focused && Self::action_available(step, action) {
            return ActionFrame::Foreground;
        }
        match action {
            StepAction::Flash => {
                if step.live {
                    ActionFrame::Accent
                } else {
                    ActionFrame::Muted
                }
            }
            StepAction::Cancel => ActionFrame::Muted,
            StepAction::End => {
                if step.end_primary && step.live {
                    ActionFrame::Accent
                } else {
                    ActionFrame::Muted
                }
            }
            StepAction::Hidden => ActionFrame::Muted,
        }
    }

    /// DialogButton.qml:47: a live button labels in the foreground, an unavailable one in disabled ink.
    #[cfg(test)]
    pub(super) fn action_ink(t: &super::cards::Tokens, available: bool) -> Hsla {
        if available {
            t.fg
        } else {
            t.controls.disabled_ink
        }
    }

    /// The step action probe: its registry key, its frame role and the exact labels of the live copy.
    pub(super) fn action(&self, draw: &Draw, input: ActionIn) -> Option<AnyElement> {
        let ActionIn {
            view,
            i18n,
            taps,
            press,
        } = input;
        let step = &view.step;
        let action = step.step_action();
        let probe = match action {
            StepAction::Flash => SEL_STEP_FLASH,
            StepAction::Cancel => SEL_STEP_CANCEL,
            StepAction::End => SEL_STEP_END,
            StepAction::Hidden => return None,
        };
        let label = match action {
            StepAction::Flash => step.action.clone(),
            StepAction::Cancel => i18n.tr("archive.cancel"),
            StepAction::End => step.end_label.clone(),
            StepAction::Hidden => return None,
        };
        let available = Self::action_available(step, action);
        let primary = Self::action_primary(step, action);
        let focus_shown = step.cursor && view.focused && available;
        let state = flea::ui_logic_file_ops::card::ButtonState {
            primary,
            focused: focus_shown,
            disabled: !available,
            hovered: step.action_hover,
            pressed: press.to > 0.,
            ..Default::default()
        };
        let look = crate::controls::button_paint(draw.t.controls, state);
        let ink = look.label;
        let wash_probe = if state.pressed {
            Some(SEL_STEP_WASH_PRESS)
        } else if state.hovered {
            Some(SEL_STEP_WASH_HOVER)
        } else {
            None
        }
        .filter(|_| available);
        let pad = px(crate::controls::button_pad(draw.s));
        let mut button = div()
            .debug_selector(|| probe.into())
            .id(probe)
            .relative()
            .h(px(crate::controls::button_height(f32::from(
                draw.px(BOARD_BODY),
            ))))
            .px(pad)
            .flex()
            .items_center()
            .text_color(ink)
            .when(primary, |button| {
                button.font_weight(gpui::FontWeight::SEMIBOLD)
            })
            .whitespace_nowrap();
        if let Some(hover) = &taps.hover {
            let hover = hover.clone();
            button = button.on_hover(move |over, window, cx| hover(over, window, cx));
        }
        let mark = div()
            .debug_selector(|| SEL_STEP_FRAME.into())
            .absolute()
            .inset_0()
            .rounded(px(crate::controls::control_radius(
                draw.r,
                crate::controls::Radius::Standard,
            )))
            .bg(look.ground)
            .children(crate::controls::button_frame(&look, draw.r))
            .when_some(wash_probe, |mark, probe| {
                mark.child(
                    div()
                        .absolute()
                        .inset_0()
                        .debug_selector(move || probe.into()),
                )
            });
        button = button.child(mark).child({
            let text = div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .text_center()
                .child(label);
            #[cfg(test)]
            let text = text.child(
                gpui::canvas(
                    |_, window, _| LABEL_INK.with(|ink| ink.set(Some(window.text_style().color))),
                    |_, _, _, _| {},
                )
                .absolute()
                .size_0(),
            );
            crate::controls::center_control_label(text, draw.px(BOARD_BODY))
        });
        if let Some(probe) = taps.action_probe.clone() {
            button = button.child(
                gpui::canvas(
                    |_, _, _| {},
                    move |painted, _, _, _| probe.set(Some((action, painted))),
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            );
        }
        Some(
            PressButton::new(button, taps, available, step.action_pressed, false)
                .into_any_element(),
        )
    }
}
