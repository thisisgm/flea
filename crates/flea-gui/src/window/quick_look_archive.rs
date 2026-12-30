//! Archive mounting for the Quick Look document factory.
use super::{super::mount::Mount, Look};
use crate::g2::doc_preview::archive::{ArchiveView, Metrics, Palette};
use crate::window::quick_look::wire::Wire;
use flea::i18n::I18n;
use gpui::{Context, Window};
use std::sync::Arc;

pub(super) fn mount(
    look: &Look,
    wire: &Wire,
    catalog: &Arc<I18n>,
    path: &str,
    hidden: bool,
    cx: &mut Context<ArchiveView>,
) -> ArchiveView {
    let folder = crate::row::marks::Mark::Folder.svg();
    let file = crate::row::marks::Mark::File.svg();
    let scale = look.scale();
    let mut view = ArchiveView::new(
        Palette {
            background: look.theme.surface,
            foreground: look.theme.foreground,
            muted: look.muted,
            muted_frame: look.theme.muted_frame,
        },
        Metrics {
            inset: scale.of(super::card::PAD),
            gap: scale.of(super::card::GAP),
            row: scale.of(22.),
            glyph: look.face.caption.into(),
            font: look.face.font.clone(),
            name: look.face.body,
            caption: look.face.caption,
        },
        look.mark.clone(),
        file,
        folder,
    );
    view.set_host(Some(Box::new(wire.clone())));
    view.set_catalog(catalog.clone(), cx);
    view.set_subject(path, hidden, cx);
    view.set_active(true, cx);
    view
}

impl crate::state::Shell {
    /// A neighbour column supplies a path without a row in the active listing.
    pub(crate) fn preview_archive_path(
        &mut self,
        side: usize,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let row = flea::protocol::RowFacts {
            name: crate::navigation::history::leaf_of(path).into(),
            icon: "package-x-generic".into(),
            ..Default::default()
        };
        self.show_doc(side, None, &row, path, Mount::Archive, window, cx);
    }
}
