//! The chrome is the window's title bar: a left press that travels past four pixels moves the window.
use super::composition::Rect;
use crate::path::{chrome::MINIMIZE, tap::within_chrome_threshold as within_threshold};
use crate::state::Shell;
use gpui::{
    canvas, prelude::*, App, Context, DispatchPhase, Entity, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Window,
};

/// One press on the chrome: where it began, and whether the window move already took it.
#[derive(Default)]
pub struct Gesture {
    origin: Option<Point<Pixels>>,
    moved: bool,
    /// The last press met no control and no crumb, so a second click there is a double click on the title bar.
    ground: bool,
}

impl Gesture {
    fn release(&mut self) {
        (self.origin, self.moved) = (None, false);
    }
}

/// Registers the chrome's press listeners for this frame; gpui takes them only while painting.
pub fn observer(shell: Entity<Shell>) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            let (down, drag, up) = (shell.clone(), shell.clone(), shell.clone());
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture {
                    down.update(cx, |shell, cx| shell.chrome_move_down(event, window, cx));
                }
            });
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture {
                    drag.update(cx, |shell, cx| shell.chrome_move_drag(event, window, cx));
                }
            });
            window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    up.update(cx, |shell, _| shell.chrome_move.release());
                }
            });
        },
    )
    .absolute()
    .size_full()
}

impl Shell {
    /// A left press on the chrome may move the window while the path editor is closed; under a card, only a header that is the title bar.
    fn chrome_move_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let again = std::mem::take(&mut self.chrome_move).ground && event.click_count == 2;
        if event.button != MouseButton::Left
            || !inside(self.geometry(window).chrome, event.position)
            || self.jobs_card_at(event.position, cx)
        {
            return;
        }
        let Some(view) = self.chrome.view.as_ref() else {
            return;
        };
        let view = view.read(cx);
        let (path, buttons) = (view.path.clone(), view.inputs.window.is_some());
        // Under a card the waiting toolbar is bare title bar, whatever its marks are.
        let shaded = view.inputs.shaded;
        let pressed = view
            .frame
            .borrow()
            .controls
            .iter()
            .position(|control| control.visible && control.contains(event.position))
            .filter(|&index| !shaded || index >= MINIMIZE);
        // The window's own buttons are never a handle for moving it.
        if !(view.inputs.live || shaded) || pressed.is_some_and(|index| index >= MINIMIZE) {
            return;
        }
        let ground = pressed.is_none() && (shaded || path.read(cx).ground_at(event.position));
        if again && buttons && ground {
            // The first click may have opened the path editor, which the title bar's double click takes back.
            path.update(cx, |path, cx| path.close(cx));
            self.window_control_action("toggleMaximize", window, cx);
            cx.stop_propagation();
            return;
        }
        let path = path.read(cx);
        if !path.editing() {
            self.chrome_move.origin = Some(event.position);
            self.chrome_move.ground = ground;
        }
    }

    /// Past the threshold the window move takes the press, so every chrome control drops its tap.
    fn chrome_move_drag(
        &mut self,
        event: &MouseMoveEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if event.pressed_button != Some(MouseButton::Left) {
            // The pointer drifts between the clicks of a double click, so only the drag ends here.
            self.chrome_move.release();
            return;
        }
        let Some(origin) = self.chrome_move.origin else {
            return;
        };
        if self.chrome_move.moved || within_threshold(origin, event.position) {
            return;
        }
        (self.chrome_move.moved, self.chrome_move.ground) = (true, false);
        if let Some(view) = self.chrome.view.clone() {
            let frame = view.read(cx).frame.clone();
            for control in &mut frame.borrow_mut().controls {
                if control.pointer_down {
                    control.set_pressed(false);
                }
            }
            view.update(cx, |_, cx| cx.notify());
        }
        request_move(window, cx);
    }
}

fn inside(rect: Rect, at: Point<Pixels>) -> bool {
    let (x, y) = (f32::from(at.x), f32::from(at.y));
    x >= rect.x && x < rect.x + rect.width && y >= rect.y && y < rect.y + rect.height
}

#[cfg(not(test))]
fn request_move(window: &Window, _: &App) {
    window.start_window_move();
}

// The test platform leaves the compositor handoff unimplemented, so tests count the request instead.
#[cfg(test)]
fn request_move(_: &Window, cx: &App) {
    super::chrome_move_tests::record(cx);
}
