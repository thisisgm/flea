//! The window's own header buttons, drawn only where the desktop leaves the window to frame itself.
use crate::state::Shell;
use flea::{jsondoc::Json, keys::actions::is_window_command, ui_logic_settings_pages::pages};
use gpui::{Context, Decorations, KeyDownEvent, Subscription, Task, Window, WindowDecorations};
use std::time::Duration;

mod layout;
pub use layout::{Buttons, Layout};

/// A desktop may refuse a live request only after gpui has assumed it, so nothing is drawn until this has passed.
const SETTLE: Duration = Duration::from_millis(250);

/// The stored Window controls choice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Mode {
    #[default]
    Auto,
    Always,
    Never,
}

impl Mode {
    pub(crate) fn stored(data: &Json) -> Self {
        match pages::word(data, &["display", "windowControls"], "auto") {
            "always" => Self::Always,
            "never" => Self::Never,
            _ => Self::Auto,
        }
    }

    /// Always asks the desktop to drop its own titlebar; the other two keep the usual negotiation.
    pub(crate) fn request(self) -> Option<WindowDecorations> {
        (self == Self::Always).then_some(WindowDecorations::Client)
    }
}

/// The session's window manager, as far as Auto needs to know it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Desktop {
    Floating,
    Tiling,
    Omarchy,
}

const TILING_SOCKETS: [&str; 4] = [
    "HYPRLAND_INSTANCE_SIGNATURE",
    "SWAYSOCK",
    "I3SOCK",
    "NIRI_SOCKET",
];
const DESKTOP_NAMES: [&str; 3] = [
    "XDG_CURRENT_DESKTOP",
    "XDG_SESSION_DESKTOP",
    "DESKTOP_SESSION",
];
const TILING_NAMES: [&str; 12] = [
    "hyprland",
    "sway",
    "niri",
    "river",
    "i3",
    "bspwm",
    "dwm",
    "qtile",
    "awesome",
    "xmonad",
    "herbstluftwm",
    "leftwm",
];

impl Desktop {
    pub(crate) fn read(omarchy: bool, variable: impl Fn(&str) -> Option<String>) -> Self {
        if omarchy {
            return Self::Omarchy;
        }
        let socket = TILING_SOCKETS
            .iter()
            .any(|name| variable(name).is_some_and(|value| !value.is_empty()));
        // Sample input: "sway:wlroots", "none+i3" and "/usr/share/xsessions/qtile" each name a tiling session.
        let named = || {
            DESKTOP_NAMES
                .iter()
                .filter_map(|name| variable(name))
                .any(|value| {
                    value
                        .split(|c: char| !c.is_ascii_alphanumeric())
                        .any(|word| {
                            TILING_NAMES
                                .iter()
                                .any(|name| word.eq_ignore_ascii_case(name))
                        })
                })
        };
        if socket || named() {
            Self::Tiling
        } else {
            Self::Floating
        }
    }

    fn current() -> Self {
        let omarchy = super::glass_tag::omarchy_present_for(
            std::env::var_os("HOME").as_deref(),
            std::env::var_os("XDG_STATE_HOME").as_deref(),
        );
        Self::read(omarchy, |name| std::env::var(name).ok())
    }
}

/// Whether the header draws window buttons. A titlebar the desktop draws always wins, whatever the setting says.
pub(crate) fn drawn(mode: Mode, decorations: Decorations, desktop: Desktop) -> bool {
    matches!(decorations, Decorations::Client { .. })
        && match mode {
            Mode::Auto => desktop == Desktop::Floating,
            Mode::Always => true,
            Mode::Never => false,
        }
}

/// What one window keeps between frames to decide its buttons.
#[derive(Default)]
pub(crate) struct Host {
    pub(crate) desktop: Option<Desktop>,
    mode: Option<Mode>,
    settling: Option<Task<()>>,
    watch: Option<Subscription>,
}

impl Shell {
    /// This frame's buttons, or None where the desktop frames the window or the setting hides them.
    pub(crate) fn window_buttons(
        &mut self,
        sidebar: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Buttons> {
        let mode = Mode::stored(&self.launch.settings.data);
        let host = &mut self.chrome.window_controls;
        // A desktop that takes the frame back says so here, so its titlebar and these buttons never share a frame.
        host.watch
            .get_or_insert_with(|| cx.observe_window_appearance(window, |_, _, cx| cx.notify()));
        let before = host.mode.replace(mode).unwrap_or(mode);
        if before.request() != mode.request() {
            let framed = window.window_decorations() == Decorations::Server;
            host.settling = (framed && mode == Mode::Always).then(|| {
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(SETTLE).await;
                    let _ = this.update(cx, |shell, cx| {
                        shell.chrome.window_controls.settling = None;
                        cx.notify();
                    });
                })
            });
            window.request_decorations(mode.request().unwrap_or(WindowDecorations::Server));
        }
        let desktop = *host.desktop.get_or_insert_with(Desktop::current);
        if host.settling.is_some() || !drawn(mode, window.window_decorations(), desktop) {
            return None;
        }
        let layout = cx.try_global::<Layout>().copied().unwrap_or_default();
        let sides = layout.supported(window.window_controls());
        Some(Buttons {
            layout: crate::path::chrome::fit_window_buttons(
                sides,
                &self.active_typeface(),
                window.viewport_size().width,
                sidebar,
            ),
            maximized: window.is_maximized(),
            fullscreen: window.is_fullscreen(),
        })
    }

    /// Runs one of the four window commands; false leaves every other action to its own owner.
    pub(crate) fn window_control_action(
        &mut self,
        action: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !is_window_command(action) {
            return false;
        }
        if action == "closeWindow" {
            // The same steps as the desktop's own close request.
            self.forget_file_drags(window, cx);
            self.carry_window_ended(window, cx);
            self.close(window, cx);
        } else {
            request(action, window, cx);
        }
        true
    }

    /// F11, or another function key bound to a window command, answers over every card, page and text field.
    pub(crate) fn window_function_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // Sample input: "f11" is a function key, which no text field reads; "f" and "home" are not.
        let number = event.keystroke.key.strip_prefix('f');
        let function = number.is_some_and(|number| number.parse::<u8>().is_ok());
        // The shortcut editor records the key instead.
        let recording = || {
            let sheet = self.settings.sheet.as_ref();
            sheet.is_some_and(|sheet| sheet.read(cx).editing())
        };
        function && !recording() && self.run_window_key(event, window, cx)
    }

    /// A chord bound to a window command, read before a menu or preview takes the key; typed text keeps its own chords.
    pub(crate) fn window_control_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let held = event.keystroke.modifiers;
        (held.control || held.alt || held.platform)
            && !self.typing_text(window, cx)
            && self.run_window_key(event, window, cx)
    }

    fn run_window_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.keyboard.composing(event) {
            return false;
        }
        let table = self.listing_shortcut(event, window);
        let custom = self.shortcut_override(table, event, window.modifiers());
        let action = super::input::shortcut_action(table, custom.as_ref());
        if !is_window_command(action) {
            return false;
        }
        event.is_held || self.window_control_action(action, window, cx)
    }

    fn typing_text(&self, window: &Window, cx: &gpui::App) -> bool {
        self.keyboard.text_owner().is_some()
            || self.path_holds_keyboard(window, cx)
            || self.panes[self.focus_side]
                .as_ref()
                .is_some_and(|host| host.filter.owner.typing() || host.jump.owner.typing())
    }
}

#[cfg(not(test))]
fn request(action: &str, window: &Window, _: &gpui::App) {
    match action {
        "minimizeWindow" => window.minimize_window(),
        "toggleMaximize" => window.zoom_window(),
        _ => window.toggle_fullscreen(),
    }
}

// The test platform leaves minimize and zoom unimplemented, so tests count those requests instead.
#[cfg(test)]
fn request(action: &str, window: &Window, cx: &gpui::App) {
    if action == "toggleFullscreen" {
        window.toggle_fullscreen();
    }
    tests::record(action, cx);
}

#[cfg(test)]
#[path = "window_controls_tests.rs"]
pub(crate) mod tests;
