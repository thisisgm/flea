//! Bar actions use the current, revealed Quick Look subject.
use super::super::{doc::Chrome, Body};
use super::{Glyph, Hit, QuickLook};
use gpui::{accesskit::Action, Context, Div, Role, Stateful, StatefulInteractiveElement};

#[cfg(test)]
#[path = "accessibility_tests.rs"]
mod tests;

pub(in crate::g2::quick_look_overlay) fn accessible_control(
    control: Stateful<Div>,
    hit: Option<Hit>,
    label: String,
    focused: bool,
    chrome: Option<&Chrome>,
    state: &QuickLook,
    cx: &Context<QuickLook>,
) -> Stateful<Div> {
    if !state.is_revealed() && !hit.is_some_and(|hit| state.chrome_visible(hit)) {
        return control;
    }
    let mut control = control.role(Role::Button).aria_label(label.clone());
    if focused {
        control = control.aria_active_descendant();
    }
    if let Some(hit) = hit.filter(|&hit| state.accessible_chrome_clickable(hit, &label, chrome)) {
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
    pub(in crate::g2::quick_look_overlay) fn chrome_visible(&self, hit: Hit) -> bool {
        self.is_revealed() || (hit == Hit::Close && self.waiting_due)
    }

    fn activate_accessible_chrome(
        &mut self,
        generation: u64,
        hit: Hit,
        label: &str,
        cx: &mut Context<Self>,
    ) {
        if generation != self.chrome_generation {
            return;
        }
        let chrome = if matches!(hit, Hit::Strip(_) | Hit::Word(_)) {
            self.plugin_chrome().or_else(|| {
                self.subject()
                    .and_then(|subject| subject.body.doc())
                    .map(|doc| doc.chrome(&self.i18n, cx))
            })
        } else {
            None
        };
        if self.accessible_chrome_clickable(hit, label, chrome.as_ref()) {
            self.activate(hit, cx);
        }
    }

    pub(super) fn accessible_chrome_clickable(
        &self,
        hit: Hit,
        label: &str,
        chrome: Option<&Chrome>,
    ) -> bool {
        if !self.chrome_visible(hit) {
            return false;
        }
        let Some(subject) = self.subject() else {
            return false;
        };
        match hit {
            Hit::Close => true,
            Hit::CopyPatch => matches!(subject.body, Body::Diff { .. }),
            Hit::Control(index) => subject
                .body
                .controls()
                .get(index)
                .is_some_and(|control| control.enabled && control.glyph == Glyph::Maximize),
            Hit::Strip(index) => chrome.is_some_and(|chrome| {
                chrome.strip.iter().any(|item| {
                    item.index == index && item.visible && item.enabled && item.label == label
                })
            }),
            Hit::Word(index) => chrome.is_some_and(|chrome| {
                chrome
                    .words
                    .get(index)
                    .is_some_and(|(word, _)| word == label)
            }),
            Hit::OpenWith | Hit::Volume => false,
        }
    }
}
