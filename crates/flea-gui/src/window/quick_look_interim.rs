//! A matching mounted column image supplies first paint, then the card decodes its original.
use super::*;
use crate::window::selection_preview::{Kind, Mounted};
use std::sync::Arc;

// Allows thumbnail rounding while rejecting a crop with a different aspect.
const ASPECT_TOLERANCE: f64 = 0.02;

impl Shell {
    pub(super) fn quick_look_media(
        &mut self,
        side: usize,
        index: usize,
        row: &RowFacts,
        kind: mount::Mount,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Option<Arc<gpui::RenderImage>>, (u32, u32)) {
        if !matches!(kind, mount::Mount::Video | mount::Mount::Audio) {
            return (None, (1, 1));
        }
        let poster = (kind == mount::Mount::Video)
            .then(|| self.quick_look_video_poster(side, index, row, cx))
            .flatten();
        let start_expanded = open_expanded(&self.launch.settings.data);
        let face = self.active_typeface();
        let card = self.quick_look_host(side, window, cx).view.read(cx);
        let expanded = if card.is_open() {
            card.is_expanded()
        } else {
            start_expanded
        };
        (
            poster,
            card.media_box(kind.state(), expanded, window, &face),
        )
    }

    pub(super) fn quick_look_video_poster(
        &self,
        side: usize,
        index: usize,
        row: &RowFacts,
        cx: &gpui::App,
    ) -> Option<Arc<gpui::RenderImage>> {
        let host = self.panes[side].as_ref()?;
        let from_column = host.preview.as_ref().and_then(|preview| {
            let preview = preview.read(cx);
            let frame = preview.drawn.as_ref()?;
            (preview.visible
                && frame.kind == Kind::Video
                && !frame.failed
                && frame.subject.directory == host.path
                && frame.subject.listing == host.pane.held.listing
                && frame.subject.index == index
                && frame.subject.row == *row)
                .then(|| frame.image.clone())
                .flatten()
        });
        from_column.or_else(|| {
            if self.view != super::super::startup::View::Grid {
                return None;
            }
            host.grid
                .as_ref()?
                .state
                .borrow()
                .drawn_picture(&host.pane.held, index)
        })
    }

    fn column_picture(
        &self,
        side: usize,
        index: usize,
        row: &RowFacts,
        path: &str,
        cx: &gpui::App,
    ) -> Option<(
        flea::ui_logic_preview_core::meta::Meta,
        Arc<gpui::RenderImage>,
    )> {
        let host = self.panes.get(side)?.as_ref()?;
        let preview = host.preview.as_ref()?.read(cx);
        let frame = preview.drawn.as_ref()?;
        if !preview.visible
            || preview.pending.is_some()
            || frame.kind != Kind::Image
            || !matches!(frame.mounted, Mounted::Basic)
            || frame.failed
            || frame.source.is_none()
            || frame.subject.directory != host.path
            || frame.subject.listing != host.pane.held.listing
            || frame.subject.index != index
            || frame.subject.row != *row
            || crate::navigation::history::join(&frame.subject.directory, &row.name) != path
            || row.link.is_some()
        {
            return None;
        }
        let meta = frame.facts.as_ref()?;
        if meta.w == 0 || meta.h == 0 || meta.raw.is_some() {
            return None;
        }
        let image = frame.image.clone()?;
        let size = image.size(0);
        let (w, h) = keys::upright(meta.w, meta.h, meta.orient);
        let ratio = f64::from(size.width.0) * h / (f64::from(size.height.0) * w);
        ((ratio - 1.).abs() <= ASPECT_TOLERANCE).then(|| (meta.clone(), image))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn show_picture(
        &mut self,
        side: usize,
        index: usize,
        row: &RowFacts,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let interim = self.column_picture(side, index, row, &path, cx);
        let (body, shape) = interim.as_ref().map_or_else(
            || {
                (
                    Body::Image {
                        path: path.clone().into(),
                        w: 0.,
                        h: 0.,
                    },
                    Shape::unknown(State::Image),
                )
            },
            |(meta, _)| {
                (
                    keys::picture(meta, path.clone(), None, &self.locale.catalog),
                    Shape {
                        kind: State::Image,
                        known: true,
                        w: meta.w.into(),
                        h: meta.h.into(),
                        orient: meta.orient.max(1),
                    },
                )
            },
        );
        let subject = Subject {
            name: row.name.clone(),
            hidden: crate::row::is_hidden_row(row),
            icon: row.icon.clone(),
            mode: row.mode,
            state: State::Image,
            shape,
            body,
        };
        let token = token();
        let line = format!(
            r#"{{"c":"meta","consumer":"quickLook","row":{index},"token":{token},"text":false,"media":false,"archive":false}}"#
        );
        let ask = Ask::Meta {
            path: path.clone(),
            link: row.link.clone(),
        };
        // Without a column frame the card reads the file's own header while meta is out (EY-521).
        let early = replies::header_path(&ask, &subject.body).filter(|_| interim.is_none());
        let host = self.quick_look_host(side, window, cx);
        host.token = token;
        host.previewer = Default::default();
        host.row = Some(index);
        host.ask = ask;
        self.show(subject, false, Some(line), window, cx);
        if self
            .quick_look
            .as_ref()
            .is_some_and(|host| !host.view.read(cx).is_revealed())
        {
            self.quick_look_header(token, early, cx);
        }
        if let (Some((_, image)), Some(host)) = (interim, self.quick_look.as_ref()) {
            host.view.update(cx, |view, cx| {
                view.picture_interim(
                    flea::bytename::exact(path),
                    image,
                    window.scale_factor().into(),
                    cx,
                );
            });
        }
    }
}
