use super::page::{Card, FormStop, Key, PluginsPage};
use flea::ui_logic_plugin_settings::schema;

impl PluginsPage {
    pub(super) fn form_action_enabled(&self) -> bool {
        match &self.card {
            Card::Add(card) => card.can_add(),
            Card::Edit { busy, text, .. } => !busy && schema::valid_text(text),
            _ => false,
        }
    }

    pub(super) fn form_focus(&self) -> FormStop {
        match &self.card {
            Card::Add(card) if card.busy => FormStop::Cancel,
            Card::Edit { busy: true, .. } => FormStop::Cancel,
            _ if self.form_stop == FormStop::Action && !self.form_action_enabled() => {
                FormStop::Field
            }
            _ => self.form_stop,
        }
    }

    pub(super) fn form_key(&mut self, key: Key) -> Option<Key> {
        if !matches!(self.card, Card::Add(_) | Card::Edit { .. }) {
            return Some(key);
        }
        let stop = self.form_focus();
        match key {
            Key::Tab | Key::BackTab => {
                if matches!(&self.card, Card::Add(card) if card.busy)
                    || matches!(&self.card, Card::Edit { busy: true, .. })
                {
                    return None;
                }
                let stops = [FormStop::Field, FormStop::Cancel, FormStop::Action];
                let stops = &stops[..if self.form_action_enabled() { 3 } else { 2 }];
                let at = stops.iter().position(|&entry| entry == stop).unwrap_or(0);
                let step = if key == Key::BackTab {
                    stops.len() - 1
                } else {
                    1
                };
                self.form_stop = stops[(at + step) % stops.len()];
                None
            }
            Key::Enter | Key::Space if stop == FormStop::Cancel => Some(Key::Escape),
            Key::Space if stop == FormStop::Action => Some(Key::Enter),
            Key::ConfirmForm => Some(Key::Enter),
            key => Some(key),
        }
    }
}
