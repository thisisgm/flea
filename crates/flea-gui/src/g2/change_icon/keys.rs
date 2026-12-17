use super::{input, Card, KeyUse, Phase};
use gpui::{App, Context, FocusHandle, KeyDownEvent, Window};

pub(super) const PRESETS: [&str; 8] = [
    "folder-code",
    "folder-documents",
    "folder-music",
    "folder-pictures",
    "folder-videos",
    "folder-download",
    "star",
    "bookmark",
];

#[derive(Clone, Copy)]
pub(super) enum Stop {
    Input,
    Preset(usize),
    Directory,
    Reset,
    Cancel,
    Apply,
}

pub(super) struct Focus {
    pub(super) input: FocusHandle,
    presets: [FocusHandle; PRESETS.len()],
    directory: FocusHandle,
    reset: FocusHandle,
    cancel: FocusHandle,
    apply: FocusHandle,
}

impl Focus {
    pub(super) fn new(cx: &App) -> Self {
        Self {
            input: cx.focus_handle(),
            presets: std::array::from_fn(|_| cx.focus_handle()),
            directory: cx.focus_handle(),
            reset: cx.focus_handle(),
            cancel: cx.focus_handle(),
            apply: cx.focus_handle(),
        }
    }

    pub(super) fn at(&self, stop: Stop) -> &FocusHandle {
        match stop {
            Stop::Input => &self.input,
            Stop::Preset(index) => &self.presets[index],
            Stop::Directory => &self.directory,
            Stop::Reset => &self.reset,
            Stop::Cancel => &self.cancel,
            Stop::Apply => &self.apply,
        }
    }
}

impl Card {
    fn stops(&self) -> Vec<Stop> {
        let mut stops = vec![Stop::Input];
        if self.editable() {
            stops.extend((0..PRESETS.len()).map(Stop::Preset));
            stops.extend(self.directory.map(|_| Stop::Directory));
            stops.push(Stop::Reset);
        }
        stops.push(Stop::Cancel);
        if self.editable() && flea::custom_icons::valid_value(&self.draft) {
            stops.push(Stop::Apply);
        }
        stops
    }

    pub(super) fn key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use super::Host as _;
        if self.phase == Phase::Saving || self.text_menu_key(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        let input_focused = self.focus.input.is_focused(window);
        let composing = input_focused && self.editor.entry.marked.is_some();
        let key = event.keystroke.key.as_str();
        match key {
            "escape" if !composing => self.close(window, cx),
            "tab" | "backtab" if !composing => {
                let stops = self.stops();
                if let Some(at) = stops
                    .iter()
                    .position(|&stop| self.focus.at(stop).is_focused(window))
                {
                    let backwards = event.keystroke.modifiers.shift || key == "backtab";
                    let step = if backwards { stops.len() - 1 } else { 1 };
                    let next = stops[(at + step) % stops.len()];
                    window.focus(self.focus.at(next), cx);
                    self.reveal_stop(next);
                    cx.notify();
                } else {
                    window.focus(&self.focus.input, cx);
                    self.reveal_stop(Stop::Input);
                }
            }
            _ if input_focused && self.editable() => match self.editor.key(event, cx) {
                KeyUse::Text => {
                    if !input::type_key(self, event, window, cx)
                        && event.keystroke.is_ime_in_progress()
                    {
                        return;
                    }
                }
                KeyUse::Handled => self.edited(cx),
                KeyUse::Command if key == "enter" && !composing => self.save(false, window, cx),
                KeyUse::Command => {}
            },
            "enter" | "space" => {
                if let Some(stop) = self
                    .stops()
                    .into_iter()
                    .find(|&stop| self.focus.at(stop).is_focused(window))
                {
                    self.activate(stop, window, cx);
                }
            }
            _ => {}
        }
        cx.stop_propagation();
    }

    pub(super) fn activate(&mut self, stop: Stop, window: &mut Window, cx: &mut Context<Self>) {
        use super::Host as _;
        match stop {
            Stop::Preset(index) => {
                self.draft = PRESETS[index].to_owned();
                self.phase = Phase::Ready;
                self.sync_editor();
            }
            Stop::Directory => self.directory = self.directory.map(|checked| !checked),
            Stop::Reset => self.save(true, window, cx),
            Stop::Cancel => self.close(window, cx),
            Stop::Apply => self.save(false, window, cx),
            Stop::Input => return,
        }
        cx.notify();
    }
}
