//! The approved media frame, optional transport, name and compact or full facts.
pub(crate) use super::fitted::column_media;
#[cfg(test)]
pub(crate) use super::fitted::column_picture;
use super::*;
use crate::g2::doc_preview::html::capture;
use crate::g2::media_preview::{
    self,
    strip::StripElement,
    view::{MediaElement, Picture},
};
use crate::{g2::quick_look_overlay::glyph::Glyph, row::marks::Mark};
use gpui::{div, prelude::*, px, IntoElement, Render, Window};

/// The frame's border, which a view laid out inside it insets by on each side.
pub(super) const FRAME_BORDER: f32 = 1.;

pub(crate) fn number(meta: Option<&Json>, key: &str) -> i64 {
    meta.and_then(|meta| meta.get(key))
        .and_then(Json::as_f64)
        .unwrap_or(0.) as i64
}

impl SelectionPreview {
    // PDF, Office and model previews hold the drag-start width to defer raster work until release.
    pub(in crate::window) fn layout_width(&self, kind: Kind) -> f32 {
        if matches!(kind, Kind::Pdf | Kind::Office | Kind::Model) {
            self.list_drag_width.unwrap_or(self.width)
        } else {
            self.width
        }
    }

    pub(super) fn shows_transport(&self, frame: &Frame) -> bool {
        !self.loading()
            && !self.manual_empty(frame)
            && self.refinement_mode != RefinementMode::Navigating
            && matches!(frame.mounted, Mounted::Media(_))
    }
}

impl Render for SelectionPreview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let exposed = self.refinement_mode != super::owner::RefinementMode::Covered;
        let navigating = self.refinement_mode == RefinementMode::Navigating;
        let settled = self.picture_resize_settled(window, cx);
        if exposed && !navigating {
            self.poll(window, cx);
        }
        if settled && self.refinement_mode == super::owner::RefinementMode::Active {
            self.refine_picture(window, cx);
        }
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        let roles =
            crate::list::Palette::inherited(&window.text_style(), theme).text_inks(window, cx);
        self.sync_document_inks(theme, roles.muted, window, cx);
        let due = self.reveal(cx);
        let replacing = self.loading();
        let navigation_mark = navigating && due;
        let loading = due
            && self.visible
            && exposed
            && (replacing || navigation_mark || self.drawn.is_none());
        self.loading_mark.show(loading, theme.accent);
        let ink = media_preview::ink::MediaInk::inherited(&window.text_style(), theme);
        let metrics = crate::list::Metrics::for_typeface(&self.face);
        let trace = self.drawn.as_ref().and_then(|frame| frame.trace.clone());
        if let Some(trace) = &trace {
            trace.observe(window, cx);
        }
        let full = trace.is_some() && self.full_quality(cx);
        let rect = self.rect.clone();
        let frames = self.frames.clone();
        let stamp = super::frame_feedback::Stamp {
            generation: self.drawn.as_ref().map_or(0, |frame| frame.generation),
            loading,
            held: self.port.0.borrow().holding && self.drawn.is_some(),
            blank: false,
        };
        let outer = gpui::canvas(
            |bounds, _, _| bounds,
            move |_, bounds, window, _| {
                *rect.borrow_mut() = Some(bounds);
                if let Some(trace) = &trace {
                    trace.stage(
                        window,
                        !stamp.loading && !stamp.held && stamp.generation != 0,
                        full,
                    );
                }
                if let Some(id) = window.current_draw_id() {
                    let mut frames = frames.borrow_mut();
                    if frames.available {
                        frames.stage(id, stamp);
                    }
                }
            },
        )
        .absolute()
        .size_full();
        let mut root = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .p(px(metrics.pad))
            .text_color(roles.foreground)
            .font_family(self.face.font.family.clone())
            .text_size(self.face.caption)
            .track_focus(&self.focus)
            // SelectionPreview.qml takes the keyboard from focusPreview alone; a click leaves the listing focused.
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .on_mouse_down(gpui::MouseButton::Left, |event, window, cx| {
                crate::g2::doc_preview::selection::clear_window(window, cx);
                // A promoted Columns row can receive its second click over the backdrop.
                if event.click_count != 2 {
                    cx.stop_propagation();
                }
            })
            .debug_selector(|| "column-preview".into())
            .child(outer);
        if let Some(frame) = self.presented().filter(|_| self.list_drag_width.is_some()) {
            root = root.w(px(self.layout_width(frame.kind)));
        }
        // A pending document lays out unseen at its frame's size, so the view sends the asks its first screen needs.
        if let Some(frame) = self.pending.as_ref().filter(|f| !f.manual)
            && let Mounted::Doc(doc) = &frame.mounted
        {
            let rows = if !self.show_full_facts(frame, window, cx) {
                1
            } else {
                self.facts(frame, cx).len()
            };
            let (width, height) = self.frame_size(frame.kind, rows);
            root = root.child(
                div()
                    .absolute()
                    .top(px(metrics.pad + FRAME_BORDER))
                    .left(px(metrics.pad + FRAME_BORDER))
                    .w(px((width - 2. * FRAME_BORDER).max(1.)))
                    .h(px((height - 2. * FRAME_BORDER).max(1.)))
                    .invisible()
                    .child(doc.element()),
            );
        }
        let gif_at = if loading || navigating {
            0
        } else {
            self.gif_frame(cx)
        };
        let Some(frame) = self.presented().filter(|_| !navigation_mark) else {
            *self.frame_rect.borrow_mut() = None;
            *self.play_rect.borrow_mut() = None;
            return root.child(
                if self.refinement_mode == super::owner::RefinementMode::Empty {
                    self.empty_list_preview(&roles)
                } else {
                    self.loading_view(roles.muted)
                },
            );
        };
        let transport = self.shows_transport(frame);
        if !transport {
            *self.play_rect.borrow_mut() = None;
        }
        let empty = self.manual_empty(frame);
        let kind = if empty { Kind::Facts } else { frame.kind };
        let full = self.show_full_facts(frame, window, cx);
        let facts = self.facts(frame, cx);
        let (row, name_row) = self.fact_row();
        let (width, height) =
            self.frame_size_with_transport(kind, if full { facts.len() } else { 1 }, transport);
        let bounds = self.frame_rect.clone();
        let frame_probe = gpui::canvas(
            |bounds, _, _| bounds,
            move |_, at, _, _| *bounds.borrow_mut() = Some(at),
        )
        .absolute()
        .size_full();
        // PreviewColumn.qml: a tall kind fills the column down to the name, so the name and facts are never cut.
        let mut media = self
            .media_frame(&roles)
            .child(frame_probe)
            .children(capture::column(frame, FRAME_BORDER, roles.muted_frame))
            .debug_selector(|| "column-preview-frame".into());
        media = if kind.tall() {
            media.flex_1().min_h_0()
        } else {
            media.h(px(height)).flex_none()
        };
        let mark_size = crate::window::preview_facts::state_mark_size(&self.face);
        let state_mark = |glyph: Glyph, ink: gpui::Hsla, note: Option<String>| {
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(metrics.gap))
                .child(crate::g2::quick_look_overlay::bar::mark(
                    glyph, mark_size, ink,
                ))
                .children(note.map(|note| div().text_color(roles.metadata).child(note)))
        };
        let failure = self.failure(frame, cx);
        if replacing {
            media = media.child(self.loading_view(roles.muted));
        } else if empty {
            media = media.child(
                state_mark(
                    Glyph::Row(Mark::File),
                    roles.muted_frame,
                    Some(self.catalog.tr("preview.no_preview")),
                )
                .debug_selector(|| "column-preview-manual-empty".into()),
            );
        } else if frame.manual {
            media = media.child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(self.catalog.tr_args("preview.loadHint", &["Ctrl+Space"])),
            );
        } else if let Some(sentence) = failure {
            media = media.child(MediaElement {
                picture: Picture::Failed { sentence },
                reserve: 0.,
                ink,
                typeface: self.face.clone(),
                cache: self.caches.view.clone(),
                painted: Default::default(),
            });
        } else if docs::code_blank(frame, cx) {
            media = media.child(
                state_mark(
                    Glyph::kind(&frame.subject.row.icon, frame.subject.row.mode),
                    roles.muted_frame,
                    None,
                )
                .debug_selector(|| "column-preview-empty-glyph".into()),
            );
        } else {
            let fitted = super::fitted::fitted(frame, width, height, window.scale_factor());
            let moving = super::picture::moving(
                frame,
                gif_at,
                width,
                height,
                window.scale_factor(),
                self.frames.clone(),
            );
            let player_failed = matches!(&frame.mounted, Mounted::Media(Some(player))
                if player.read(cx).status() == flea::ui_logic_media_preview::player::Status::Failed);
            media = match &frame.mounted {
                Mounted::Pdf(pdf) => media.child(pdf.clone()),
                Mounted::Model(model) => media.child(model.clone()),
                Mounted::Doc(doc) => media.child(doc.element()),
                // v0.3.12 keeps an audio file's cover in the frame through play, pause and seek.
                Mounted::Media(_) if frame.kind == Kind::Audio && fitted.is_some() => {
                    media.children(fitted)
                }
                // PreviewColumn.qml: the column's audio frame is one centred mark; a failed player draws its failure below.
                Mounted::Media(_) if frame.kind == Kind::Audio && !player_failed => media.child(
                    state_mark(
                        Glyph::kind(&frame.subject.row.icon, frame.subject.row.mode),
                        roles.muted_frame,
                        None,
                    )
                    .debug_selector(|| "column-audio-mark".into()),
                ),
                Mounted::Media(player) => {
                    // Audio took its mark above, so a frame with no player yet is a video's poster.
                    let picture = column_media(
                        player.as_ref().map(|player| player.read(cx)),
                        frame.image.clone(),
                        &self.catalog,
                    );
                    let failed = matches!(picture, Picture::Failed { .. });
                    let element = MediaElement {
                        picture,
                        reserve: 0.,
                        ink,
                        typeface: self.face.clone(),
                        cache: self.caches.view.clone(),
                        painted: player
                            .as_ref()
                            .map_or_else(Default::default, |p| p.read(cx).painted.clone()),
                    };
                    media.child(Self::video_frame(failed, element, cx))
                }
                _ if frame.kind == Kind::Folder => media.child(
                    state_mark(Glyph::Row(Mark::Folder), roles.muted_frame, None)
                        .debug_selector(|| "list-preview-folder".into()),
                ),
                _ if frame.kind == Kind::Multi => {
                    media.child(multi::stack(&frame.subject, mark_size, roles.muted_frame))
                }
                _ if moving.is_some() => media.children(moving),
                _ if fitted.is_some() => media.children(fitted),
                _ if frame.kind == Kind::Symlink => {
                    media.child(state_mark(Glyph::Row(Mark::Symlink), roles.symlink, None))
                }
                _ if frame.kind == Kind::Facts => media.child(state_mark(
                    Glyph::Row(Mark::File),
                    roles.muted_frame,
                    Some(self.catalog.tr("preview.no_preview")),
                )),
                _ => media.child(state_mark(
                    Glyph::kind(&frame.subject.row.icon, frame.subject.row.mode),
                    roles.muted_frame,
                    frame
                        .thumb_answered
                        .then(|| self.catalog.tr("preview.no_thumb")),
                )),
            };
        }
        // Paint last so opaque documents cannot cover the edge. Keep a pixel of known backing.
        if self.focus.contains_focused(window, cx) {
            let mut backing = roles.background;
            backing.a = 1.;
            media = media.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .bottom_0()
                    .w(px(crate::controls::EDGE + 1.))
                    .bg(backing)
                    .child(crate::controls::edge(roles.controls.focus)),
            );
        }
        // File content keeps its own layout in a mirrored window; the name and facts below mirror.
        root = root
            .flex()
            .flex_col()
            .gap(px(metrics.gap))
            .child(crate::locale_geometry::unmirrored(media));
        if empty {
            return root;
        }
        if let Mounted::Media(Some(player)) = &frame.mounted {
            player
                .read(cx)
                .track_transport(transport.then_some(&self.caches.strip));
        }
        if let (true, Mounted::Media(player)) = (transport, &frame.mounted) {
            let entity = cx.entity().downgrade();
            let on_input = Rc::new(move |input, window: &mut Window, cx: &mut gpui::App| {
                let _ = entity.update(cx, |view, cx| view.play(input, window, cx));
            });
            let at = self.play_rect.clone();
            let record = gpui::canvas(
                |bounds, _, _| bounds,
                move |_, bounds, _, _| *at.borrow_mut() = Some(bounds),
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full();
            root = root.child(
                div()
                    .relative()
                    .w_full()
                    .h(px(media_preview::ink::size::STRIP))
                    .when(is_split_view(self.mode), |strip| strip.flex_none())
                    .debug_selector(|| "column-preview-transport".into())
                    .child(StripElement {
                        view: media_preview::surface::column_view(
                            player.as_ref().map(|p| p.read(cx)),
                            number(frame.meta.as_ref(), "ms"),
                            cx,
                        ),
                        ink,
                        typeface: self.face.clone(),
                        cache: self.caches.strip.clone(),
                        on_input,
                    })
                    .child(record),
            );
        }
        super::selectable::facts(
            self,
            frame,
            root,
            (row, name_row, width, &roles),
            full.then_some(facts),
            window,
            cx,
        )
    }
}

#[cfg(test)]
#[path = "selection_preview_render_tests.rs"]
mod tests;
