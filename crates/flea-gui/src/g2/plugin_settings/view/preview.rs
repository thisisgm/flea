//! The Icons page's preview card: six sample items drawn with the icons the live plugin answers, so a set,
//! accent or variant shows as it is picked, each over its caption. A sample with no answered icon draws Flea's
//! built-in mark.
use super::{AnyRow, PluginsPane};
use crate::g2::plugin_settings::mark::metrics as m;
use crate::g2::plugin_settings::recipe::corners;
use crate::g2::plugins::file_icons;
use crate::row::marks::Mark as RowMark;
use gpui::{canvas, div, prelude::*, px, Context, SharedString, TransformationMatrix, Window};

/// A folder, a document, an image, a PDF, a video and an archive, each with the mark it falls back to and its
/// caption's catalog key.
pub(crate) const SAMPLES: [(&str, RowMark, &str); 6] = [
    ("inode/directory", RowMark::Folder, "plugins.preview.folder"),
    ("text/plain", RowMark::FileText, "plugins.preview.text"),
    ("image/png", RowMark::Image, "plugins.preview.image"),
    ("application/pdf", RowMark::File, "plugins.preview.pdf"),
    ("video/mp4", RowMark::Film, "plugins.preview.video"),
    (
        "application/zip",
        RowMark::Archive,
        "plugins.preview.archive",
    ),
];

impl PluginsPane {
    /// The row the card sits above: the first setting on a file-icons plugin's page.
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

    /// The card, from the label column to the right rail; an enabled plugin's answered icons load for this pane
    /// alone. Six equal columns hold each 32 logical pixel icon over its caption. It draws no border, its
    /// corners follow the compositor and it is no row, so keys and reveals pass over it.
    pub(super) fn preview(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyRow {
        let live = self
            .page
            .open_plugin()
            .is_some_and(|plugin| plugin.enabled && plugin.failure.is_none());
        let side = m::PREVIEW_ICON;
        let icons: Vec<Option<SharedString>> = SAMPLES
            .iter()
            .map(|(mime, ..)| live.then(|| file_icons::resolve_mime(mime, cx)).flatten())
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
        let t = self.tokens;
        let caption_ink = t.showcase_ink();
        let columns = SAMPLES
            .iter()
            .zip(icons)
            .enumerate()
            .map(|(n, ((_, mark, key), icon))| {
                let mark = *mark;
                let ink = t.muted_frame;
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
                let caption = div()
                    .max_w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(self.input_typeface.caption)
                    .line_height(gpui::relative(1.2))
                    .text_color(caption_ink)
                    .child(SharedString::from(self.page.catalog().tr(key)));
                let column = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(self.px(m::PREVIEW_CAPTION_GAP));
                self.probe
                    .attach(column, format!("preview-column:{n}"))
                    .child(
                        self.probe
                            .attach(div().relative().flex_none(), format!("preview:{n}"))
                            .child(sample),
                    )
                    .child(self.probe.attach(caption, format!("preview-caption:{n}")))
            });
        let card = self
            .probe
            .attach(div(), "preview")
            .w_full()
            .min_w_0()
            .flex()
            .pt(self.px(m::PREVIEW_PAD))
            .pb(self.px(m::PREVIEW_PAD) - self.px(m::PREVIEW_BASELINE_INSET))
            .bg(t.showcase())
            .rounded(px(corners(self.radius).0))
            .children(columns);
        div()
            .relative()
            .id("st2-preview")
            .flex()
            .pl(self.px(m::PAD_X) + self.indent())
            .pr(self.px(m::PAD_X))
            .py(self.px(m::PREVIEW_ABOVE))
            .child(card)
    }
}
