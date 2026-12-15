//! Settings facts that live outside ui.json: the rail's favourite inspection and the window's scale.
use crate::state::Shell;
use flea::ui_logic_settings_pages::Text;
use gpui::{App, Context, Window};

impl Shell {
    /// An open panel restates a favourite the rail found missing, and a scale after a monitor move.
    pub(super) fn sync_settings_facts(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(view) = self.settings.panel.clone() else {
            return;
        };
        let statuses = self.favourite_statuses(cx);
        let scale = f64::from(window.scale_factor());
        view.update(cx, |view, cx| {
            let facts = &mut view.panel.facts;
            if facts.favourite_statuses != statuses || facts.monitor_scale != scale {
                facts.favourite_statuses = statuses;
                facts.monitor_scale = scale;
                view.panel.rebuild();
                cx.notify();
            }
        });
    }

    // The rail's inspection keyed by favourite index, laid out in Places order with no line for a healthy one.
    fn favourite_statuses(&self, cx: &App) -> Vec<Text> {
        let Some(join) = &self.rail else {
            return Vec::new();
        };
        let places = join.places.read(cx).places.read(cx);
        let statuses = &places.favourites.statuses;
        let len = statuses.keys().max().map_or(0, |last| last + 1);
        (0..len)
            .map(|index| match statuses.get(&index) {
                Some(line) if !line.is_empty() => Text::data(line.clone()),
                _ => Text::Empty,
            })
            .collect()
    }
}
