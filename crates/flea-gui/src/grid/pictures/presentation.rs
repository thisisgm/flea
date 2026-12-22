//! Publish decoded pictures at the window's frame cadence.
use super::{decode, Pictures, Slot};
use gpui::{AnyWindowHandle, App, AsyncApp, Context, EntityId, Task, Window};
use std::{
    cell::RefCell,
    collections::VecDeque,
    rc::{Rc, Weak},
};

/// Uploads a moving Grid can take without costing its frame.
pub(in crate::grid) const PER_FRAME: usize = 4;
/// A Grid at rest shows a screen of cached pictures in two or three steps instead of ten.
const REST_PER_FRAME: usize = 16;

#[derive(Default)]
pub(super) struct Payload(RefCell<Option<Option<decode::Decoded>>>);

pub(super) struct Request {
    pub(super) target: Option<u32>,
    pub(super) payload: Rc<Payload>,
    pub(super) _task: Task<()>,
}

impl Request {
    pub(super) fn pixels(&self) -> u64 {
        self.payload
            .0
            .borrow()
            .as_ref()
            .and_then(Option::as_ref)
            .map_or(0, |decoded| {
                let size = decoded.image.size(0);
                size.width.0 as u64 * size.height.0 as u64
            })
    }
}

#[derive(Default)]
pub(super) struct Presentation {
    window: Option<AnyWindowHandle>,
    pub(super) owner: Option<(AsyncApp, EntityId)>,
    pending: VecDeque<(usize, Weak<Payload>)>,
    armed: bool,
    refinement_budget: usize,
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

    pub(super) fn start_decode<T: 'static>(
        self: &Rc<Self>,
        row: usize,
        file: String,
        target: Option<u32>,
        shrink: Option<Task<Option<decode::Decoded>>>,
        cx: &mut Context<T>,
    ) -> Request {
        let payload = Rc::new(Payload::default());
        let request = Rc::downgrade(&payload);
        let pictures = Rc::downgrade(self);
        let lease = crate::heap_trim::begin_decode(cx);
        let task = cx.spawn(async move |this, cx| {
            let decoded = match shrink {
                Some(work) => work.await,
                None => decode::load_file(&file, target, cx, lease).await,
            };
            let _ = this.update(cx, |_, cx| {
                if let (Some(pictures), Some(payload)) = (pictures.upgrade(), request.upgrade()) {
                    pictures.present(row, &payload, decoded, cx);
                }
            });
        });
        Request {
            target,
            payload,
            _task: task,
        }
    }

    pub(super) fn present<T: 'static>(
        self: &Rc<Self>,
        row: usize,
        payload: &Rc<Payload>,
        decoded: Option<decode::Decoded>,
        cx: &mut Context<T>,
    ) {
        *payload.0.borrow_mut() = Some(decoded);
        let window = self.presentation.borrow().window;
        let Some(window) = window else {
            if self.promote(row, payload) {
                cx.notify();
            }
            return;
        };
        self.presentation
            .borrow_mut()
            .pending
            .push_back((row, Rc::downgrade(payload)));
        let owner = cx.entity_id();
        let _ = window.update(cx, |_, window, _| self.arm_presentation(window, owner));
    }

    fn promote(&self, row: usize, payload: &Rc<Payload>) -> bool {
        let decoded = payload.0.borrow_mut().take();
        let Some(decoded) = decoded else {
            return false;
        };
        let initial = {
            let map = self.map.borrow();
            match map.slots.get(&row) {
                Some(Slot::Decoding {
                    file,
                    identity,
                    image,
                    request,
                }) if Rc::ptr_eq(payload, &request.payload) => {
                    (file.clone(), identity.clone(), *image)
                }
                Some(Slot::Ready {
                    redecoding: Some(request),
                    ..
                }) if Rc::ptr_eq(payload, &request.payload) => {
                    let target = request.target;
                    drop(map);
                    self.redecoded(row, target, decoded);
                    return true;
                }
                _ => return false,
            }
        };
        let (file, identity, image) = initial;
        self.decoded(row, file, identity, image, decoded);
        true
    }

    pub(super) fn claim_refinement(self: &Rc<Self>, window: &Window, owner: EntityId) -> bool {
        self.arm_presentation(window, owner);
        let mut presentation = self.presentation.borrow_mut();
        if let Some(remaining) = presentation.refinement_budget.checked_sub(1) {
            presentation.refinement_budget = remaining;
            true
        } else {
            false
        }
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
        let limit = {
            let map = self.map.borrow();
            if map.list {
                usize::MAX
            } else if map.motion.moving(cx.background_executor().now()) {
                PER_FRAME
            } else {
                REST_PER_FRAME
            }
        };
        let mut count = 0;
        loop {
            let next = self.presentation.borrow_mut().pending.pop_front();
            let Some((row, payload)) = next else { break };
            if payload
                .upgrade()
                .is_some_and(|payload| self.promote(row, &payload))
            {
                count += 1;
                if count == limit {
                    break;
                }
            }
        }
        let mut state = self.presentation.borrow_mut();
        state.armed = false;
        state
            .pending
            .retain(|(_, payload)| payload.strong_count() != 0);
        state.refinement_budget = PER_FRAME.saturating_sub(count);
        let more = !state.pending.is_empty();
        drop(state);
        cx.notify(owner);
        if more {
            self.arm_presentation(window, owner);
        }
    }
}

#[cfg(test)]
#[path = "presentation_tests.rs"]
mod tests;
