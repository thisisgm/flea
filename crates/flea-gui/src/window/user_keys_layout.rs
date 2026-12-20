//! Cache actual compiled-map samples by layout generation, reading direction and requested modifier/Caps state.
use super::super::input::{event_inputs, read_inputs};
use flea::keys::{
    self,
    user::{Projection, Sample},
};
use gpui::{Capslock, KeyDownEvent, Keystroke, Modifiers};

#[derive(Default)]
pub(crate) struct Cache {
    identity: Option<String>,
    // A mirrored window asks the key table for the other arrow, so its samples answer for another action.
    mirrored: bool,
    attempted: Vec<u8>,
    pub(crate) projection: Projection,
}

impl Cache {
    pub(crate) fn current(&self, identity: &str, mirrored: bool) -> bool {
        self.identity.as_deref() == Some(identity) && self.mirrored == mirrored
    }

    pub(crate) fn refresh(
        &mut self,
        (identity, mirrored): (&str, bool),
        masks: impl IntoIterator<Item = u8>,
        mut samples: impl FnMut(Modifiers, Capslock) -> Option<Vec<(Keystroke, Modifiers)>>,
    ) {
        if !self.current(identity, mirrored) {
            self.identity = Some(identity.into());
            self.mirrored = mirrored;
            self.attempted.clear();
            self.projection = Projection::default();
        }
        for mask in masks {
            if self.attempted.contains(&mask) {
                continue;
            }
            self.attempted.push(mask);
            let modifiers = Modifiers {
                control: mask & keys::CONTROL != 0,
                shift: mask & keys::SHIFT != 0,
                alt: mask & keys::ALT != 0,
                platform: mask & keys::SUPER != 0,
                ..Default::default()
            };
            let states = [false, true].map(|on| samples(modifiers, Capslock { on }));
            let [Some(base), Some(caps)] = states else {
                continue;
            };
            self.projection.modifiers.push(mask);
            for ((keystroke, held), caps_lock) in base
                .into_iter()
                .map(|stroke| (stroke, false))
                .chain(caps.into_iter().map(|stroke| (stroke, true)))
            {
                // These raw candidates analyze conflicts only; native dispatch keeps its composition guards.
                let event = KeyDownEvent {
                    keystroke,
                    is_held: false,
                    prefer_character_input: false,
                };
                if let Some(sample) = Sample::new(event_inputs(&event, held)) {
                    // Dispatch reads the listing mirrored in a right-to-left window, and so does each verdict.
                    let read = read_inputs(&event, held, mirrored);
                    self.projection
                        .samples
                        .push(sample.with_caps_lock(caps_lock).read_as(read));
                }
            }
        }
    }
}

impl super::Join {
    pub(crate) fn resolve(&mut self, preset: &str) {
        self.facts.resolve(preset, &self.layout.projection);
    }
}

impl crate::state::Shell {
    pub(crate) fn refresh_user_keys_layout(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        if !self
            .user_keys
            .layout
            .current(cx.keyboard_layout().id(), self.mirrored())
        {
            self.user_keys_changed(window, cx);
        }
    }

    /// The language turned the window around with no key pressed since: sample again, so Settings and the sheet show
    /// each binding's standing as the next key press will find it.
    pub(crate) fn reread_user_keys(&mut self, cx: &mut gpui::Context<Self>) {
        if self
            .user_keys
            .layout
            .current(cx.keyboard_layout().id(), self.mirrored())
        {
            return;
        }
        self.project_user_keys(cx);
        let preset = self.key_preset().to_owned();
        self.user_keys.resolve(&preset);
        self.sync_settings_user_keys(cx);
    }

    pub(super) fn project_user_keys(&mut self, cx: &gpui::Context<Self>) {
        let mapper = cx.keyboard_mapper().clone();
        let masks = self
            .user_keys
            .facts
            .keys
            .bindings
            .iter()
            .flat_map(|binding| binding.required_modifiers());
        let layout = (cx.keyboard_layout().id(), self.mirrored());
        self.user_keys
            .layout
            .refresh(layout, masks, |modifiers, caps| {
                #[cfg(test)]
                if let Some(samples) = self.user_keys.sample_keys {
                    return samples(modifiers, caps);
                }
                mapper.shortcut_samples(modifiers, caps)
            });
    }
}
