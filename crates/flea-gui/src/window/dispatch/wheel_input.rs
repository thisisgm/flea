//! Action wheel keyboard/pointer modal handlers and action/convert routing.
use crate::{
    g2::action_wheel::{
        model::{Mode, WheelChoice},
        view::{hit_hub, hit_outside_dial},
    },
    state::Shell,
};
use gpui::{Context, KeyDownEvent, MouseDownEvent, Window};
use std::path::Path;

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
            } else {
                wheel.close();
            }
            cx.notify();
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
            wheel.close();
            cx.notify();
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
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_action_wheel(cx);
        cx.stop_propagation();
    }

    fn wheel_selected_paths(&self, side: usize) -> Vec<String> {
        let Some(host) = self.panes[side].as_ref() else {
            return Vec::new();
        };
        let rows: Vec<usize> = if host.selected.is_empty() {
            host.pane
                .held
                .row(host.pane.cursor)
                .map(|_| vec![host.pane.cursor])
                .unwrap_or_default()
        } else {
            host.selected.clone()
        };
        rows.into_iter()
            .filter_map(|idx| host.pane.held.row(idx))
            .map(|row| {
                Path::new(&host.path)
                    .join(&row.name)
                    .to_string_lossy()
                    .into_owned()
            })
            .collect()
    }

    pub(crate) fn dispatch_wheel_choice(
        &mut self,
        side: usize,
        choice: WheelChoice,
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
                let paths = self.wheel_selected_paths(side);
                if !paths.is_empty() {
                    self.plugin_shelve(side, paths, window, cx);
                }
            }
            WheelChoice::CompressZip => {
                let paths = self.wheel_selected_paths(side);
                if !paths.is_empty() {
                    self.compress_zip_from_wheel(side, paths, window, cx);
                }
            }
            WheelChoice::Terminal => {
                if let Some(host) = self.panes[side].as_ref() {
                    self.open_terminal(side, host.pane.path().to_owned(), window, cx);
                }
            }
            WheelChoice::Convert { path, format } => {
                self.start_wheel_convert(side, path, format, cx);
            }
        }
    }
}
