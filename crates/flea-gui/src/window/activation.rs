use crate::{navigation::watch::Front, state::Shell};
use gpui::{Context, Window};

impl Shell {
    pub(crate) fn subscribe_activation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.subscribe_blur(window, cx);
        let mut front = Front::default();
        front.turn(window.is_window_active());
        cx.observe_window_activation(window, move |shell, window, cx| {
            shell.plugin_rail_focus(window.is_window_active(), cx);
            if front.turn(window.is_window_active()) {
                if shell.settings.sheet.is_some() {
                    shell.resample_shortcuts(window, cx);
                }
                shell.window_returned(window, cx);
                if let Some(join) = &shell.rail {
                    join.devices
                        .update(cx, |source, cx| source.on_window_activated(cx));
                }
            }
        })
        .detach();
    }
}
