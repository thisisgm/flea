//! Compatibility entry points use VF3's shared target and feedback owner for every view.
use super::*;

impl Shell {
    /// Source-window keys reach every destination's existing shared drag cue.
    pub(crate) fn root_modifiers_changed(
        &mut self,
        event: &gpui::ModifiersChangedEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if cx.try_global::<Drags>().is_none() {
            self.run_card_modifiers(event, window, cx);
            return;
        }
        if let Some(drags) = cx.try_global::<Drags>() {
            for hover in drags.hovers.values() {
                if let Some(hover) = hover.borrow_mut().as_mut() {
                    hover.ctrl = event.modifiers.control;
                    hover.shift = event.modifiers.shift;
                }
            }
        }
        self.file_drag_modifiers(event.modifiers, cx);
        self.refresh_drag_feedback(window, cx);
        self.run_card_modifiers(event, window, cx);
        for handle in cx.windows() {
            if handle.window_id().as_u64() == window_key(window) {
                continue;
            }
            if let Some(handle) = handle.downcast::<Self>() {
                let _ = handle.update(cx, |shell, window, cx| shell.refresh_file_cue(window, cx));
            } else if let Some(handle) = handle.downcast::<crate::window::root::Root>() {
                let _ = handle.update(cx, |root, window, cx| {
                    root.shell
                        .update(cx, |shell, cx| shell.refresh_file_cue(window, cx));
                });
            }
        }
    }

    /// A lift still held elsewhere keeps its unnamed line; a lift whose native drag ended is dropped here.
    pub(crate) fn settle_row_drag(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.clear_file_cue(window, cx);
        let key = window_key(window);
        let held = cx
            .try_global::<Drags>()
            .and_then(|d| d.held.get(&key))
            .is_some_and(|held| held.borrow().is_some());
        self.clear_rail_aim(window, cx);
        if held {
            self.say_held_drag(window, cx);
        } else {
            cx.default_global::<Drags>().take_lift(key);
        }
    }

    /// Retires an outgoing native lift whose platform session ended without disturbing a newer lift or an active incoming drag.
    pub(super) fn retire_source_drag(
        &mut self,
        serial: u64,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let key = window_key(window);
        if cx
            .default_global::<Drags>()
            .retire_lift(key, serial)
            .is_none()
        {
            return;
        }
        let (own_cue, incoming_line) = cx.try_global::<Drags>().map_or((false, false), |drags| {
            let cue = drags
                .cue
                .as_ref()
                .filter(|(owner, _)| *owner == key)
                .map(|(_, cue)| cue.own);
            (
                cue == Some(true),
                cue == Some(false) && drags.said.contains_key(&key),
            )
        });
        if own_cue {
            self.clear_file_cue(window, cx);
        }
        if incoming_line {
            let had_aim = cx
                .try_global::<Drags>()
                .is_some_and(|drags| drags.aims.contains_key(&key));
            if had_aim {
                cx.global_mut::<Drags>().aims.remove(&key);
                self.strip.bar.hover_exited();
                if let Some(join) = &self.rail {
                    join.places.update(cx, |producer, cx| {
                        let mut model = producer.model.borrow_mut();
                        if model.drop_target.take().is_some() {
                            drop(model);
                            cx.notify();
                        }
                    });
                }
            }
            cx.notify();
        } else {
            self.clear_rail_aim(window, cx);
        }
    }

    /// A release ends the drag: a lift that no target took and the platform does not hold goes with its line.
    pub(super) fn settle_release(&mut self, window: &Window, cx: &mut Context<Self>) {
        let key = window_key(window);
        if !cx.has_active_drag()
            && !cx.default_global::<Drags>().handed(key)
            && cx.default_global::<Drags>().take(key).is_some()
        {
            self.settle_row_drag(window, cx);
        }
    }
}

#[cfg(test)]
use super::super::files::Arrived;
#[cfg(test)]
#[path = "row_drop_tests.rs"]
mod tests;
