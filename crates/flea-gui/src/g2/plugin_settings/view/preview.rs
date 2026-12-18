//! The Icons page's preview strip: six sample items drawn with the icons the live plugin answers, so a set,
//! accent or variant shows as it is picked. A sample with no answered icon draws Flea's built-in mark.
use super::{AnyRow, PluginsPane};
use crate::g2::plugin_settings::mark::metrics as m;
use crate::g2::plugin_settings::recipe::corners;
use crate::g2::plugins::file_icons;
use crate::row::marks::Mark as RowMark;
use gpui::{canvas, div, prelude::*, px, Context, SharedString, TransformationMatrix, Window};

/// A folder, a document, an image, a PDF, a video and an archive, each with the mark it falls back to.
pub(crate) const SAMPLES: [(&str, RowMark); 6] = [
    ("inode/directory", RowMark::Folder),
    ("text/plain", RowMark::FileText),
    ("image/png", RowMark::Image),
    ("application/pdf", RowMark::File),
    ("video/mp4", RowMark::Film),
    ("application/zip", RowMark::Archive),
];

impl PluginsPane {
    /// The row the strip sits above: the first setting on a file-icons plugin's page.
    pub(super) fn preview_at(&self) -> Option<usize> {
        let plugin = self.page.open_plugin()?;
        let kinds = &plugin.manifest.kinds;
        if plugin.shelf.is_some() || !kinds.iter().any(|kind| kind == "file-icons") {
            return None;
        }
        let first = plugin.manifest.schema.first()?;
        let id = format!("{}:{}", plugin.manifest.id, first.key);
        self.page.rows().iter().position(|row| row.id() == id)
    }

    /// The strip, aligned with the label column; an enabled plugin's answered icons load for this pane alone.
    pub(super) fn preview(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyRow {
        let live = self
            .page
            .open_plugin()
            .is_some_and(|plugin| plugin.enabled && plugin.failure.is_none());
        let side = self.scale().of(m::PREVIEW_ICON);
        let icons: Vec<Option<SharedString>> = SAMPLES
            .iter()
            .map(|(mime, _)| live.then(|| file_icons::resolve_mime(mime, cx)).flatten())
            .collect();
        crate::g2::context_menus::app_icons::load_for(
            icons.iter().flatten().cloned(),
            side,
            Some((window.window_handle(), cx.entity_id())),
            window,
            cx,
        );
        #[cfg(test)]
        {
            self.previewed = icons.clone();
        }
        let well = self.tokens.well();
        let ink = self.tokens.muted_frame;
        let tiles = SAMPLES
            .iter()
            .zip(icons)
            .enumerate()
            .map(|(n, ((_, mark), icon))| {
                let mark = *mark;
                let sample = canvas(
                    |_, _, _| (),
                    move |at, _, window, cx| {
                        let drawn = icon.as_ref().is_some_and(|icon| {
                            file_icons::paint_icon(icon, side, at, None, window, cx)
                        });
                        if !drawn {
                            let (key, data) = mark.svg();
                            let unit = TransformationMatrix::unit();
                            let _ = window.paint_svg(at, key, Some(data), unit, ink, cx);
                        }
                    },
                )
                .size(px(side))
                .flex_none();
                self.probe
                    .attach(div().relative().flex_none(), format!("preview:{n}"))
                    .child(sample)
            });
        let strip = div()
            .flex()
            .flex_wrap()
            .min_w_0()
            .gap(self.px(m::PREVIEW_GAP))
            .p(self.px(m::PREVIEW_INSET))
            .bg(well.ground)
            .rounded(px(corners(self.radius).0))
            .children(tiles);
        self.probe
            .attach(div().relative(), "preview")
            .id("st2-preview")
            .flex()
            .pl(self.px(m::PAD_X + m::SLOT + m::GAP))
            .pr(self.px(m::PAD_X))
            .py(self.px(m::PREVIEW_INSET))
            .child(strip)
    }
}
