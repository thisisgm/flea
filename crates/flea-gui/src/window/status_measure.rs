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

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{px, TestAppContext};

    #[gpui::test]
    fn smooth_footer_reuses_layouts_until_their_inputs_change(cx: &mut TestAppContext) {
        let mut cx = cx.add_empty_window();
        cx.update(|window, _| {
            let mut lines = Lines::default();
            let style = window.text_style();
            let counts = ("2 items".into(), "64 GB free".into());
            let measure =
                |lines: &mut Lines, words: &(SharedString, SharedString), width, style| {
                    lines.prepare(words.clone(), width, px(12.), style, window)(words.0.as_ref())
                };
            let width = measure(&mut lines, &counts, 550., style.clone());
            let first = lines.layouts["2 items"].clone();
            assert_eq!(measure(&mut lines, &counts, 550., style.clone()), width);
            assert!(Arc::ptr_eq(&first, &lines.layouts["2 items"]));

            drop(lines.prepare(counts.clone(), 620., px(12.), style.clone(), window));
            assert!(lines.layouts.is_empty());
            measure(&mut lines, &counts, 620., style.clone());
            let changed_ink = TextStyle {
                color: style.color.opacity(0.4),
                ..style
            };
            drop(lines.prepare(counts.clone(), 620., px(12.), changed_ink.clone(), window));
            assert!(lines.layouts.is_empty());
            measure(&mut lines, &counts, 620., changed_ink.clone());
            let next = ("3 items".into(), counts.1);
            drop(lines.prepare(next, 620., px(12.), changed_ink, window));
            assert!(lines.layouts.is_empty());
        });
    }
}
