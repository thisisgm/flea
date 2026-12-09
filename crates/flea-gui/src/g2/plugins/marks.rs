//! Plugin SVG marks shared by the rail and file menu, read off the UI thread.
use super::Host;
use crate::g2::plugin_settings::load::read_mark;
use flea::ui_logic_plugin_settings::{wire::Plugin, PluginMark};
use flea::ui_logic_rail_places::rail::OwnedMark;
use gpui::Context;
use std::{
    collections::{hash_map::DefaultHasher, HashSet},
    hash::{Hash, Hasher},
    sync::Arc,
};

impl Host {
    pub(super) fn load_marks(&mut self, cx: &mut Context<Self>) {
        // A relist can replace an asset at the same path. Keep its mark until the new read lands.
        self.mark_reads.clear();
        let wanted: HashSet<String> = self
            .plugins
            .iter()
            .map(|p| p.mark_path.clone())
            .filter(|p| !p.is_empty())
            .collect();
        if self.marks.keys().any(|path| !wanted.contains(path)) {
            Arc::make_mut(&mut self.marks).retain(|path, _| wanted.contains(path));
        }
        for path in wanted {
            self.mark_reads.push(cx.spawn(async move |this, cx| {
                let data = cx
                    .background_executor()
                    .spawn(async move {
                        let mark = read_mark(&path).map(|svg| {
                            let mut hasher = DefaultHasher::new();
                            svg.hash(&mut hasher);
                            PluginMark {
                                path: path.clone(),
                                svg,
                                fingerprint: hasher.finish(),
                            }
                        });
                        (path, mark)
                    })
                    .await;
                let (path, mark) = data;
                let _ = this.update(cx, |host, cx| {
                    if host.marks.get(&path) == mark.as_ref() {
                        return;
                    }
                    let marks = Arc::make_mut(&mut host.marks);
                    match mark {
                        Some(mark) => marks.insert(path, mark),
                        None => marks.remove(&path),
                    };
                    cx.notify();
                });
            }));
        }
    }

    /// The plugin's loaded mark, which its rail rows draw in place of their glyph.
    pub(crate) fn mark(&self, plugin: &Plugin) -> Option<OwnedMark> {
        self.marks.get(&plugin.mark_path).cloned()
    }
}
