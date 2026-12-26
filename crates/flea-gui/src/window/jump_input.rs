//! Keyboard and wire routing for the live fuzzy jump strip.
use super::*;

impl Shell {
    /// Handle keys while jump is typing, and plain Escape while a committed jump stands.
    pub(crate) fn jump_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let side = self.focus_side;
        let active = self.panes[side]
            .as_ref()
            .filter(|host| host.jump.owner.up() && !host.search.owner.active());
        let Some(host) = active else {
            return false;
        };
        if !host.jump.owner.typing() {
            if crate::window::input::modifiers(event.keystroke.modifiers) != 0
                || event.keystroke.key != "escape"
            {
                return false;
            }
            if !event.is_held {
                self.jump_update(
                    side,
                    |jump, _| {
                        jump.close();
                        None
                    },
                    cx,
                );
            }
            return true;
        }
        let stroke = &event.keystroke;
        if matches!(stroke.key.as_str(), "up" | "down")
            && crate::window::input::modifiers(stroke.modifiers) == 0
            && !self.keyboard.composing(event)
        {
            if host.jump.owner.oldest().is_none() {
                self.jump_update(
                    side,
                    |jump, pane| {
                        jump.step_match(stroke.key == "down", pane);
                        None
                    },
                    cx,
                );
            }
            return true;
        }
        if self.jump_entry_key(event, cx) {
            return true;
        }
        let selected = self.panes[side]
            .as_ref()
            .is_some_and(|h| h.jump.owner.entry.borrow().copyable().is_some());
        match self.classify_query_key(event, window, selected) {
            Classified::Paste => {
                let pasted = self.clipboard_text(cx);
                self.jump_update(side, |jump, pane| jump.typed(&pasted, pane), cx);
                true
            }
            Classified::Key(key) => {
                let mut consumed = true;
                self.jump_update(
                    side,
                    |jump, pane| {
                        let (hit, ask) = jump.line_key(key, pane);
                        consumed = hit;
                        ask
                    },
                    cx,
                );
                consumed
            }
        }
    }

    /// Route one `fuzzyjumped` backend line to this pane's jump owner.
    pub(crate) fn jump_line(&mut self, side: usize, line: &str, cx: &mut Context<Self>) -> bool {
        if !line.contains("\"fuzzyjumped\"") {
            return false;
        }
        let Some(host) = self.panes.get_mut(side).and_then(Option::as_mut) else {
            return false;
        };
        match wire::read(line, host.jump.owner.oldest()) {
            Ok(Line::Other) => false,
            Ok(Line::Stale) => true,
            Ok(Line::Answer(ans)) => {
                self.jump_update(
                    side,
                    |jump, pane| {
                        let _ = jump.receive(ans, pane);
                        None
                    },
                    cx,
                );
                true
            }
            Err(detail) => {
                let failure = crate::backend::Failure {
                    key: "window.backend_protocol",
                    detail,
                };
                host.record_error(failure, &self.locale);
                true
            }
        }
    }
}
