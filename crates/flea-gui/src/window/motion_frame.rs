use crate::state::Shell;
use gpui::{
    prelude::*, AnyElement, AnyView, App, Context, Empty, Entity, Render, StyleRefinement,
    Subscription, Window,
};

#[derive(Default)]
pub(super) struct MotionFrames {
    panes: Option<[Entity<PaneMotion>; 2]>,
    pending: bool,
    changed: bool,
    selective: bool,
    slots_changed: bool,
    shell_changed: Option<Subscription>,
}

impl MotionFrames {
    pub(super) fn mounted(&self) -> bool {
        self.panes.is_some()
    }
}

impl super::composition::Slots {
    pub(super) fn child(&self, view: AnyView) -> AnyElement {
        if self.motion.mounted() && !self.motion.slots_changed {
            view.cached(StyleRefinement::default().size_full())
                .into_any_element()
        } else {
            view.into_any_element()
        }
    }
}

pub(super) struct PaneMotion;

impl Render for PaneMotion {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui::IntoElement {
        Empty
    }
}

impl Shell {
    pub(super) fn mount_motion(
        &mut self,
        cx: &mut Context<Self>,
    ) -> ([Entity<PaneMotion>; 2], bool) {
        let motion = &mut self.slots.motion;
        if motion.shell_changed.is_none() {
            motion.shell_changed = Some(cx.observe(&cx.entity(), |shell, _, _| {
                shell.slots.motion.changed = true;
            }));
        }
        let panes = motion
            .panes
            .get_or_insert_with(|| std::array::from_fn(|_| cx.new(|_| PaneMotion)))
            .clone();
        // GPUI forces nested caches to refresh while rebuilding a cached parent.
        let pending = std::mem::take(&mut motion.pending);
        let changed = std::mem::take(&mut motion.changed);
        motion.selective = pending && !changed;
        motion.slots_changed = false;
        (panes, motion.selective)
    }

    pub(crate) fn refresh_shared_slots(&mut self) {
        self.slots.motion.slots_changed |= self.slots.motion.selective;
    }

    pub(crate) fn notify_pane_motion(&mut self, side: usize, cx: &mut Context<Self>) {
        let gesture = self.panes[side]
            .as_ref()
            .is_some_and(|host| host.input.grab.is_some() || host.input.band.is_some());
        if let Some(panes) = &self.slots.motion.panes {
            if !gesture && self.visual.pending.is_none() && !cx.has_active_drag() {
                self.slots.motion.pending = true;
                App::notify(cx, panes[side].entity_id());
                return;
            }
        }
        cx.notify();
    }

    pub(crate) fn next_pane_frame(side: usize, window: &Window, cx: &Context<Self>) {
        let shell = cx.entity().downgrade();
        window.on_next_frame(move |_, cx| {
            let _ = shell.update(cx, |shell, cx| shell.notify_pane_motion(side, cx));
        });
    }
}

#[cfg(test)]
pub(crate) use tests::{built, Slot};

#[cfg(test)]
#[path = "motion_frame_tests.rs"]
mod tests;
