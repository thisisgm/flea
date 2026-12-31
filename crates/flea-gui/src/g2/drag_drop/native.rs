//! Native registration and payload retain the current router and cancellation owners.
use super::*;

/// What a drag of files offers the platform, which asks once and cannot add a type later: a lift still waiting for its paths offers nothing and arms the same drag again.
pub(super) fn offered(
    shell: &gpui::WeakEntity<Shell>,
    seed: Seed,
    window: &mut Window,
    cx: &mut App,
) -> Option<ExternalDragPayload> {
    let owner = shell.upgrade()?;
    if !cx.try_global::<Drags>()?.awaits_paths(window_key(window)) {
        return owner.read(cx).file_drag_payload(window, cx);
    }
    arm(shell.clone(), seed, window, cx);
    None
}

// The held drag starts over in place, and asks for its payload again once it leaves the window.
fn arm(shell: gpui::WeakEntity<Shell>, seed: Seed, window: &mut Window, cx: &mut App) {
    let (picture, cursor) = (flock(cx), cx.active_drag_cursor_style());
    let again = move |window: &mut Window, cx: &mut App| offered(&shell, seed, window, cx);
    cx.start_drag(seed, picture, Point::default(), Some(Box::new(again)));
    if let Some(cursor) = cursor {
        cx.set_active_drag_cursor_style(cursor, window);
    }
}

fn held_move(position: Point<gpui::Pixels>, window: &mut Window, cx: &mut App) {
    let held = gpui::MouseMoveEvent {
        position,
        pressed_button: Some(gpui::MouseButton::Left),
        modifiers: window.modifiers(),
    };
    window.dispatch_event(gpui::PlatformInput::MouseMove(held), cx);
}

/// The paths the lift `serial` waited for are settled. GPUI hands a drag to the platform on a move past the window's edge, so this sends that move; the platform answers with the real pointer.
pub(super) fn offer_now(
    shell: gpui::WeakEntity<Shell>,
    seed: Seed,
    serial: u64,
    window: &Window,
    cx: &mut App,
) {
    window.defer(cx, move |window, cx| {
        let key = window_key(window);
        let drags = cx.default_global::<Drags>();
        let waited = drags.lifts.get(&key);
        if waited.is_none_or(|lift| lift.serial != serial) || !cx.has_active_drag() {
            return;
        }
        let pointer = window.mouse_position();
        cx.default_global::<Drags>().handing_over = true;
        held_move(gpui::point(gpui::px(-1.), pointer.y), window, cx);
        cx.default_global::<Drags>().handing_over = false;
        // Refused: the pointer goes back to where it is, and leaving the window asks the platform again.
        if cx.has_active_drag() {
            held_move(pointer, window, cx);
        }
        if cx.has_active_drag() {
            arm(shell, seed, window, cx);
        } else {
            cx.default_global::<Drags>().set_handed(key, true);
        }
    });
}

/// A button released before the handover reached the compositor: it ignores such a drag and still sends the release here. The drag is Flea's again, so this release lands it like any other. A drop elsewhere or a new press ends that chance, because a release seen after either is another gesture's.
fn take_back(event: &gpui::MouseUpEvent, window: &mut Window, cx: &mut App) {
    let key = window_key(window);
    let drags = cx.default_global::<Drags>();
    if !drags.handed(key) || event.button != gpui::MouseButton::Left || cx.has_active_drag() {
        return;
    }
    let drags = cx.default_global::<Drags>();
    drags.set_handed(key, false);
    let side = drags.lifts.get(&key).map(|lift| lift.side);
    if let Some(side) = side
        && window.cancel_drag(cx)
    {
        let picture = flock(cx);
        cx.start_drag(Seed { side }, picture, Point::default(), None);
    }
}

/// Follows every press and release this window gets, over any part of it and outside it; a div hears only those over itself.
pub(super) fn gestures(shell: gpui::WeakEntity<Shell>) -> impl gpui::IntoElement {
    use gpui::{DispatchPhase::Capture, Styled};
    let paint = move |_, _, window: &mut Window, _: &mut App| {
        window.on_mouse_event(|_: &gpui::MouseDownEvent, phase, window, cx| {
            if phase == Capture {
                let key = window_key(window);
                cx.default_global::<Drags>().set_handed(key, false);
            }
        });
        window.on_mouse_event(move |event: &gpui::MouseUpEvent, phase, window, cx| {
            if phase == Capture {
                take_back(event, window, cx);
                let shell = shell.clone();
                // Runs after the drop targets have had this release.
                window.defer(cx, move |window, cx| {
                    let _ = shell.update(cx, |shell, cx| shell.settle_release(window, cx));
                });
            }
        });
    };
    gpui::canvas(|_, _, _| {}, paint).absolute()
}

impl Shell {
    /// Registers this window with the process router and follows the drops it accepts; once per window.
    pub fn follow_file_drags(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = window_key(window);
        if cx.default_global::<Drags>().clients.contains_key(&key) {
            return;
        }
        let (send, receive) = async_channel::unbounded();
        let held = cx
            .global_mut::<Drags>()
            .held
            .entry(key)
            .or_default()
            .clone();
        let shared = router::shared(cx);
        let hover = cx
            .global_mut::<Drags>()
            .hovers
            .entry(key)
            .or_default()
            .clone();
        let (ended, receive_end) = async_channel::unbounded();
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(serial) = receive_end.recv().await {
                let _ = this.update_in(cx, |shell, window, cx| {
                    shell.retire_source_drag(serial, window, cx)
                });
            }
        })
        .detach();
        let registration = shared.register(Rc::new(Files {
            window: key,
            send,
            held,
            hover,
            ended: Some(ended),
        }));
        cx.global_mut::<Drags>().clients.insert(key, registration);
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(arrived) = receive.recv().await {
                let _ = this.update_in(cx, |shell, window, cx| {
                    shell.land_arrived(arrived, window, cx)
                });
            }
        })
        .detach();
        // Tests draw their pictures themselves, so no test's schedule gains a task unless its process asks for it.
        #[cfg(test)]
        if !image::REHEARSES_IN_TESTS.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        image::rehearse(window, cx);
    }

    /// The live lift and its captured flock are handed to the platform together.
    pub fn file_drag_payload(&self, window: &Window, cx: &App) -> Option<ExternalDragPayload> {
        let drags = cx.try_global::<Drags>()?;
        let key = window_key(window);
        let payload = drags.lifts.get(&key)?.payload();
        Some(
            drags
                .flocks
                .get(&key)
                .map_or(payload.clone(), |flock| flock.read(cx).native(payload)),
        )
    }

    /// Escape during this window's own drag: the drag ends where it started and nothing moves.
    pub fn escape_file_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let key = window_key(window);
        let lifted = cx.default_global::<Drags>().take(key).is_some();
        self.clear_file_rest(window, cx);
        self.clear_file_cue(window, cx);
        self.clear_rail_aim(window, cx);
        lifted && window.cancel_drag(cx)
    }
}
