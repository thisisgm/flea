//! Bar actions use the current, revealed Quick Look subject.
use super::{Glyph, Hit, QuickLook};
use gpui::{accesskit::Action, Context, Div, Role, Stateful, StatefulInteractiveElement};

pub(in crate::g2::quick_look_overlay) fn accessible_control(
    control: Stateful<Div>,
    hit: Option<Hit>,
    label: String,
    focused: bool,
    state: &QuickLook,
    cx: &Context<QuickLook>,
) -> Stateful<Div> {
    if !state.is_revealed() {
        return control;
    }
    let mut control = control.role(Role::Button).aria_label(label.clone());
    if focused {
        control = control.aria_active_descendant();
    }
    if let Some(hit) = hit {
        let owner = cx.entity().downgrade();
        let generation = state.chrome_generation;
        control = control.on_a11y_action(Action::Click, move |_, _, cx| {
            let _ = owner.update(cx, |state, cx| {
                state.activate_accessible_chrome(generation, hit, &label, cx);
            });
        });
    }
    control
}

impl QuickLook {
    fn activate_accessible_chrome(
        &mut self,
        generation: u64,
        hit: Hit,
        label: &str,
        cx: &mut Context<Self>,
    ) {
        if !self.is_revealed() || generation != self.chrome_generation {
            return;
        }
        let Some(subject) = self.subject() else {
            return;
        };
        let live = match hit {
            Hit::Close => true,
            Hit::CopyPatch => matches!(subject.body, super::super::Body::Diff { .. }),
            Hit::Control(index) => subject
                .body
                .controls()
                .get(index)
                .is_some_and(|control| control.enabled && control.glyph == Glyph::Maximize),
            Hit::Strip(index) => subject.body.doc().is_some_and(|doc| {
                doc.chrome(&self.i18n, cx).strip.iter().any(|item| {
                    item.index == index && item.visible && item.enabled && item.label == label
                })
            }),
            Hit::Word(index) => subject.body.doc().is_some_and(|doc| {
                doc.chrome(&self.i18n, cx)
                    .words
                    .get(index)
                    .is_some_and(|(word, _)| word == label)
            }),
            Hit::OpenWith => false,
        };
        if live {
            self.activate(hit, cx);
        }
    }
}
