use foldhash::HashMap;
use gpui::{LineLayout, Pixels, SharedString, TextStyle, Window};
use std::sync::Arc;

#[derive(PartialEq)]
struct Key {
    counts: SharedString,
    disk: SharedString,
    width: f32,
    size: Pixels,
    style: TextStyle,
    scale: f32,
}

#[derive(Default)]
pub(super) struct Lines {
    key: Option<Key>,
    layouts: HashMap<String, Arc<LineLayout>>,
}

impl Lines {
    pub(super) fn prepare<'a>(
        &'a mut self,
        text: (SharedString, SharedString),
        width: f32,
        size: Pixels,
        style: TextStyle,
        window: &'a Window,
    ) -> impl FnMut(&str) -> f32 + 'a {
        let key = Key {
            counts: text.0,
            disk: text.1,
            width,
            size,
            style: style.clone(),
            scale: window.scale_factor(),
        };
        if self.key.as_ref() != Some(&key) {
            self.layouts.clear();
            self.key = Some(key);
        }
        let system = window.text_system();
        move |text| {
            if let Some(line) = self.layouts.get(text) {
                return line.width.into();
            }
            let line = system.layout_line(text, size, &[style.to_run(text.len())], None);
            let width = line.width.into();
            self.layouts.insert(text.into(), line);
            width
        }
    }
}
