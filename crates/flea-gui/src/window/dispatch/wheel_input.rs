//! Action wheel keyboard/pointer modal handlers and snapshot-validated action/convert routing.
use crate::{
    g2::action_wheel::{
        model::{Mode, PendingWheelChoice, WheelChoice},
        view::{hit_hub, hit_outside_dial},
    },
    state::Shell,
};
use gpui::{Context, KeyDownEvent, MouseDownEvent, Window};

fn validation_action(choice: &WheelChoice) -> &'static str {
    match choice {
        WheelChoice::Copy => "copy",
        WheelChoice::MoveTo => "moveTo",
        WheelChoice::CopyPath => "copyPath",
        WheelChoice::Shelf => "addToShelf",
        WheelChoice::CompressZip => "compress:zip",
        WheelChoice::Terminal => "openTerminal",
        WheelChoice::Convert { .. } => "convertbatch",
    }
}

impl Shell {
    pub(crate) fn action_wheel_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(wheel) = self.action_wheel.as_mut().filter(|w| w.opened) else {
            return false;
        };
        let key = event.keystroke.key.as_str();
        let text = event.keystroke.key_char.as_deref().unwrap_or("");
        if key == "escape" {
            if wheel.mode == Some(Mode::Convert) {
                wheel.set_mode(Mode::Actions);
                cx.notify();
            } else {
                let _ = self.close_action_wheel(window, cx);
            }
            return true;
        }
        if key == "backspace" {
            if wheel.mode == Some(Mode::Convert) {
                wheel.set_mode(Mode::Actions);
                cx.notify();
            }
            return true;
        }
        if key == "tab" || text == "c" {
            wheel.toggle_convert();
            cx.notify();
            return true;
        }
        if matches!(key, "left" | "up") || matches!(text, "h" | "k") {
            wheel.step(-1);
            cx.notify();
            return true;
        }
        if matches!(key, "right" | "down") || matches!(text, "l" | "j") {
            wheel.step(1);
            cx.notify();
            return true;
        }
        if matches!(key, "enter" | "return" | "space") {
            if let Some(idx) = wheel.highlighted {
                let side = wheel.side;
                if let Some(choice) = wheel.choose(idx) {
                    self.dispatch_wheel_choice(side, choice, window, cx);
                }
            } else if !wheel.items.is_empty() {
                wheel.highlighted = Some(0);
            }
            cx.notify();
            return true;
        }
        true
    }

    pub(crate) fn action_wheel_click(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (x, y) = (f32::from(event.position.x), f32::from(event.position.y));
        let Some(wheel) = self.action_wheel.as_mut().filter(|w| w.opened) else {
            return;
        };
        if hit_outside_dial(wheel, x, y) {
            let _ = self.close_action_wheel(window, cx);
            return;
        }
        wheel.pointer_at(x, y);
        if let Some(idx) = wheel.highlighted {
            let side = wheel.side;
            if let Some(choice) = wheel.choose(idx) {
                self.dispatch_wheel_choice(side, choice, window, cx);
            }
        } else if wheel.mode == Some(Mode::Convert) && hit_hub(wheel, x, y) {
            wheel.set_mode(Mode::Actions);
        }
        cx.notify();
        cx.stop_propagation();
    }

    pub(crate) fn action_wheel_right_click(
        &mut self,
        _event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_action_wheel(window, cx);
        cx.stop_propagation();
    }

    pub(crate) fn send_wheel_validate(
        &mut self,
        side: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((id, action)) = self.action_wheel.as_mut().and_then(|wheel| {
            let pending = wheel.pending.as_mut()?;
            let capture = wheel.capture.as_ref()?;
            if pending.capture_id != capture.id || !capture.ready {
                return None;
            }
            pending.validating = true;
            Some((capture.id, validation_action(&pending.choice)))
        }) else {
            return;
        };
        if let Some(wheel) = self.action_wheel.as_ref() {
            if let Some(capture) = wheel.capture.as_ref() {
                if !self.wheel_identity_matches(side, capture) {
                    self.wheel_refuse(side, None, window, cx);
                    return;
                }
            }
        }
        self.menu_send(
            side,
            format!(r#"{{"c":"menuaction","op":"validate","id":{id},"action":"{action}"}}"#),
            cx,
        );
    }

    pub(crate) fn dispatch_wheel_choice(
        &mut self,
        side: usize,
        choice: WheelChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_side = side;
        let Some(capture) = self.action_wheel.as_ref().and_then(|w| w.capture.clone()) else {
            self.set_wheel_gate(side, false, window, cx);
            return;
        };
        if capture.failed || !self.wheel_identity_matches(side, &capture) {
            self.wheel_refuse(side, None, window, cx);
            return;
        }
        // Defer to backend validation whenever the snapshot is live or when selected rows extend
        // outside the currently held scroll window so off-window indices are never dropped.
        let need_backend = capture.ready || capture.held_paths.len() < capture.rows.len();
        if need_backend {
            if let Some(wheel) = self.action_wheel.as_mut() {
                wheel.pending = Some(PendingWheelChoice {
                    capture_id: capture.id,
                    choice,
                    validating: false,
                });
            }
            if capture.ready {
                self.send_wheel_validate(side, window, cx);
            }
            return;
        }
        self.close_wheel_snapshot(side, capture.id, cx);
        self.set_wheel_gate(side, false, window, cx);
        self.execute_wheel_choice(side, choice, capture.held_paths, capture.path, window, cx);
    }

    pub(crate) fn execute_wheel_choice(
        &mut self,
        side: usize,
        choice: WheelChoice,
        paths: Vec<String>,
        dir_path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_side = side;
        match choice {
            WheelChoice::Copy => {
                self.clipboard_action("copy", window, cx);
            }
            WheelChoice::MoveTo => {
                let row = self.panes[side].as_ref().and_then(|host| {
                    host.pane
                        .held
                        .row(host.pane.cursor)
                        .map(|_| host.pane.cursor)
                        .or_else(|| {
                            host.selected
                                .iter()
                                .copied()
                                .find(|&r| host.pane.held.row(r).is_some())
                        })
                });
                if let Some(row) = row {
                    self.open_menu(side, Some(row), (0.0, 0.0), window, cx);
                    if self.menu.captured.is_some() {
                        self.menu.pending = Some(("moveTo".into(), String::new()));
                    }
                }
            }
            WheelChoice::CopyPath => {
                self.clipboard_copy_path(window, cx);
            }
            WheelChoice::Shelf => {
                if !paths.is_empty() {
                    self.plugin_shelve(side, paths, window, cx);
                }
            }
            WheelChoice::CompressZip => {
                if !paths.is_empty() {
                    self.compress_zip_from_wheel(side, paths, window, cx);
                }
            }
            WheelChoice::Terminal => {
                self.open_terminal(side, dir_path, window, cx);
            }
            WheelChoice::Convert { path, format } => {
                let resolved = paths.into_iter().next().unwrap_or(path);
                self.start_wheel_convert(side, resolved, format, cx);
            }
        }
    }
}
