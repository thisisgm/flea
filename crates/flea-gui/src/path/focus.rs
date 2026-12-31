//! Tab enters the toolbar's first live glyph forward and its last backward, as ChromeKeys.enter does.
use crate::{
    input::focus::Stop,
    state::Shell,
    window::{input::shortcut_action, startup::View},
};
use flea::keys::Match;
use gpui::{Context, KeyDownEvent, Window};

impl Shell {
    pub(crate) fn chrome_pane_action(
        &mut self,
        action: &'static str,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.keyboard.disarm();
        if event.is_held && crate::window::input::held_blocked(action) {
            return;
        }
        let before = self.keyboard.context;
        self.keyboard.context = flea::keys::Context::Listing;
        self.run_key_action(action, Default::default(), false, false, window, cx);
        if matches!(self.focus_view(window, cx), "chrome" | "rail") {
            self.keyboard.context = before;
        }
    }

    pub(crate) fn sync_chrome_stops(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A page over the folder keeps the toolbar and the tabs, so the ring walks them there too.
        let geometry = self.geometry(window);
        // The path's editor keeps the keys until it closes.
        let typing = self
            .chrome
            .view
            .as_ref()
            .is_some_and(|chrome| chrome.read(cx).path.read(cx).editing());
        let stops = [
            (
                "chrome",
                self.dual_focus.chrome.clone(),
                geometry.chrome.height > 0.,
                typing,
            ),
            (
                "strip",
                self.dual_focus.strip.clone(),
                self.slots.tabs.is_some() && geometry.tabs.height > 0.,
                false,
            ),
        ];
        for (name, handle, drawn, keeps) in stops {
            if drawn {
                self.input.register(Stop {
                    name,
                    handle,
                    context: flea::keys::Context::Panel,
                });
                continue;
            }
            self.input.remove(name);
            // An idle undrawn stop hands the keyboard to the list stop, as when the rail hides.
            if !keeps && handle.contains_focused(window, cx) {
                window.focus(&self.overlay_return_focus(cx), cx);
                self.keyboard.context = flea::keys::Context::Listing;
            }
        }
    }

    pub(crate) fn enter_chrome(&self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chrome) = &self.chrome.view else {
            return;
        };
        let chrome = chrome.read(cx);
        let frame = chrome.frame.borrow();
        let mut live = super::chrome::ORDER.into_iter().filter(|&index| {
            let control = frame.controls[index];
            control.reachable && control.enabled
        });
        let target = if forward {
            live.next()
        } else {
            live.next_back()
        };
        let handle = target.map(|index| chrome.focus[index].clone());
        drop(frame);
        if let Some(handle) = handle {
            window.focus(&handle, cx);
        }
    }

    pub(crate) fn enter_strip(&mut self, forward: bool) {
        let tabs = &self.strip.tabs[self.focus_side];
        self.strip.bar.focused_index = if forward {
            tabs.current()
        } else {
            tabs.count()
        };
    }

    /// ChromeKeys.act reads these keys before the preset; Tab still walks the outer ring.
    pub(crate) fn chrome_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let stop = self.focus_view(window, cx);
        if !matches!(stop, "chrome" | "strip") || self.keyboard.composing(event) {
            return false;
        }
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        let blocked = modifiers.control || modifiers.alt || modifiers.platform;
        if matches!(key, "tab" | "backtab") && !blocked {
            return false;
        }
        let owns = !blocked
            && matches!(
                key,
                "left" | "right" | "up" | "down" | "home" | "end" | "enter" | "space"
            );
        let dual = self.view == View::Dual;
        if !owns && (dual || stop == "chrome") {
            let table = self.listing_shortcut(event, window);
            let preset_key = matches!(table, Match::Action(_));
            let custom = self.shortcut_override(table, event, window.modifiers());
            let action = shortcut_action(table, custom.as_ref());
            if dual && crate::dual::focuses_pane(action) {
                self.focus_drawn_pane(action, window, cx);
                return true;
            }
            if stop == "chrome" && crate::window::input::pane_action(action) {
                self.chrome_pane_action(action, event, window, cx);
                return true;
            }
            if stop == "chrome" && preset_key && crate::window::rail::window_action(action) {
                let before = self.keyboard.context;
                self.keyboard.context = flea::keys::Context::Listing;
                if !event.is_held || !crate::window::input::held_blocked(action) {
                    self.run_key_action(action, Default::default(), false, false, window, cx);
                }
                if self.dual_focus.chrome.contains_focused(window, cx) {
                    self.keyboard.context = before;
                }
                return true;
            }
        }
        if blocked {
            return true;
        }
        if key == "escape" {
            self.input_action("escape", window, cx);
            return true;
        }
        let press = matches!(key, "enter" | "space");
        let mirrored = window.layout_mirrored();
        if stop == "strip" {
            let count = self.strip.tabs[self.focus_side].count();
            if count <= 1 || self.slots.tabs.is_none() {
                self.input_action("escape", window, cx);
                return false;
            }
            let at = self.strip.bar.focused_index.min(count);
            if press {
                let hit = if at < count {
                    crate::tabs::bar::Hit::Tab(at)
                } else {
                    crate::tabs::bar::Hit::New
                };
                self.input_action("escape", window, cx);
                self.tab_tap_hit(hit, false, window, cx);
            } else if let Some(to) = target(key, Some(at), count + 1, mirrored) {
                self.strip.bar.focused_index = to;
                cx.notify();
            }
            return true;
        }
        self.sync_chrome(window, cx);
        let Some(chrome) = &self.chrome.view else {
            return false;
        };
        let chrome = chrome.read(cx);
        let frame = chrome.frame.borrow();
        let live: Vec<_> = chrome
            .walk()
            .into_iter()
            .filter(|&index| {
                let control = frame.controls[index];
                chrome.inputs.live && control.reachable && control.enabled
            })
            .collect();
        let focused = chrome
            .focus
            .iter()
            .position(|handle| handle.is_focused(window));
        let at = focused.and_then(|index| live.iter().position(|live| *live == index));
        let to = if press && at.is_none() {
            live.iter()
                .enumerate()
                .min_by_key(|(_, index)| index.abs_diff(focused.unwrap_or(0)))
                .map(|(at, _)| at)
        } else {
            target(key, at, live.len(), mirrored)
        };
        let handle = to.map(|to| chrome.focus[live[to]].clone());
        let activation = press.then(|| at.map(|at| live[at])).flatten();
        let keep = activation.map(|index| chrome.focus[index].clone());
        drop(frame);
        if live.is_empty() {
            self.input_action("escape", window, cx);
            return false;
        }
        if let Some(handle) = handle {
            window.focus(&handle, cx);
            cx.notify();
        }
        if let Some(index) = activation {
            // The glyph invokes the same action as a pointer, then keeps focus unless it opened a field or Settings.
            self.keyboard.context = flea::keys::Context::Listing;
            self.chrome_action(super::chrome::ACTIONS[index], window, cx);
            if !matches!(index, 2 | 3 | 9 | super::chrome::SIDEBAR) {
                window.focus(&keep.expect("activated glyph"), cx);
                self.keyboard.context = flea::keys::Context::Panel;
            }
            cx.notify();
        }
        true
    }
}

fn target(key: &str, at: Option<usize>, count: usize, mirrored: bool) -> Option<usize> {
    let last = count.checked_sub(1)?;
    let key = match (mirrored, key) {
        (true, "left") => "right",
        (true, "right") => "left",
        _ => key,
    };
    Some(match key {
        "home" => 0,
        "end" => last,
        "left" => at.unwrap_or(0).saturating_sub(1),
        "right" => at.map_or(0, |at| (at + 1).min(last)),
        _ => return None,
    })
}

#[cfg(test)]
#[test]
fn chrome_and_tab_focus_mirrors_left_and_right_in_rtl() {
    assert_eq!(target("right", Some(1), 4, false), Some(2));
    assert_eq!(target("left", Some(1), 4, false), Some(0));
    assert_eq!(target("left", Some(1), 4, true), Some(2));
    assert_eq!(target("right", Some(1), 4, true), Some(0));
    assert_eq!(target("home", Some(2), 4, true), Some(0));
    assert_eq!(target("end", Some(2), 4, true), Some(3));
}
