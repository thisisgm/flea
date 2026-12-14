//! Publish decoded pictures at the window's frame cadence.
use super::Pictures;
use gpui::{AnyWindowHandle, App, AsyncApp, Context, EntityId, Window};
use std::{collections::VecDeque, rc::Rc};

const PER_FRAME: usize = 4;
type Completion = Box<dyn FnOnce(&Pictures)>;

#[derive(Default)]
pub(super) struct Presentation {
    window: Option<AnyWindowHandle>,
    pub(super) owner: Option<(AsyncApp, EntityId)>,
    pending: VecDeque<Completion>,
    armed: bool,
    pub(super) refinement_budget: usize,
}

impl Pictures {
    pub(super) fn attach<T: 'static>(&self, window: &Window, cx: &Context<T>) {
        let mut presentation = self.presentation.borrow_mut();
        let handle = window.window_handle();
        let owner = cx.entity_id();
        if presentation.window != Some(handle)
            || presentation
                .owner
                .as_ref()
                .is_none_or(|(_, id)| *id != owner)
        {
            presentation.window = Some(handle);
            presentation.owner = Some((cx.to_async(), owner));
        }
    }

    pub(super) fn present<T: 'static>(
        self: &Rc<Self>,
        cx: &mut Context<T>,
        complete: impl FnOnce(&Self) + 'static,
    ) {
        let window = self.presentation.borrow().window;
        let Some(window) = window else {
            complete(self);
            cx.notify();
            return;
        };
        self.presentation
            .borrow_mut()
            .pending
            .push_back(Box::new(complete));
        let owner = cx.entity_id();
        let _ = window.update(cx, |_, window, _| self.arm_presentation(window, owner));
    }

    pub(super) fn arm_presentation(self: &Rc<Self>, window: &Window, owner: EntityId) {
        let mut state = self.presentation.borrow_mut();
        if state.armed {
            return;
        }
        state.armed = true;
        let pictures = Rc::downgrade(self);
        window.on_next_frame(move |window, cx| {
            if let Some(pictures) = pictures.upgrade() {
                pictures.presentation_frame(window, cx, owner);
            }
        });
    }

    fn presentation_frame(self: &Rc<Self>, window: &Window, cx: &mut App, owner: EntityId) {
        let grid = self.map.borrow().target.is_none();
        let (batch, more) = {
            let mut state = self.presentation.borrow_mut();
            let count = if grid {
                PER_FRAME.min(state.pending.len())
            } else {
                state.pending.len()
            };
            let batch: Vec<_> = state.pending.drain(..count).collect();
            state.armed = false;
            state.refinement_budget = PER_FRAME.saturating_sub(count);
            (batch, !state.pending.is_empty())
        };
        for complete in batch {
            complete(self);
        }
        cx.notify(owner);
        if more {
            self.arm_presentation(window, owner);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{AppContext, Render, TestAppContext};
    use std::cell::Cell;

    struct Host;

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui::IntoElement {
            gpui::div()
        }
    }

    #[gpui::test]
    fn thumbnail_burst_has_one_callback_per_frame_and_four_promotions(cx: &mut TestAppContext) {
        let pictures = Rc::new(Pictures::default());
        let window = cx.add_window(|_, _| Host);
        let presented = Rc::new(Cell::new(0));
        let owner = window
            .update(cx, |_, window, cx| {
                pictures.attach(window, cx);
                cx.entity()
            })
            .unwrap();
        owner.update(cx, |_, cx| {
            for _ in 0..10 {
                let presented = presented.clone();
                pictures.present(cx, move |_| presented.set(presented.get() + 1));
            }
        });
        for count in [4, 8, 10] {
            cx.update_window(window.into(), |_, window, cx| {
                assert_eq!(window.simulate_next_frame(cx), 1);
                assert_eq!(presented.get(), count);
            })
            .unwrap();
        }
        cx.update_window(window.into(), |_, window, cx| {
            assert_eq!(window.simulate_next_frame(cx), 0);
        })
        .unwrap();
    }
}
