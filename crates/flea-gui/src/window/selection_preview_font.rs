//! The column's font specimen uses the same view and request IDs as Quick Look.
use super::{
    docs::Look,
    wire::{font_reply, Wire},
    Frame, Mounted, RefinementMode, SelectionPreview,
};
use crate::{g2::doc_preview::font, palette::Theme};
use flea::{i18n::I18n, jsondoc::Json};
use gpui::{App, AppContext, Context, Entity, Hsla, Window};
use std::sync::Arc;

pub(super) fn mount(
    path: &str,
    size: u64,
    look: &Look,
    wire: &Wire,
    catalog: &Arc<I18n>,
    window: &Window,
    cx: &mut Context<SelectionPreview>,
) -> Entity<font::FontView> {
    cx.new(|cx| {
        let mut view = font::FontView::new(
            font::Theme::for_face(
                look.theme.foreground,
                look.theme.background,
                look.muted,
                &look.face,
            ),
            font::Metrics::from(&look.face),
            look.mark.clone(),
            cx,
        );
        view.set_column(true);
        view.set_inks(look.theme.code_inks);
        view.set_host(Some(Box::new(wire.clone())));
        view.set_catalog(catalog.clone(), cx);
        view.set_subject(path, size, cx);
        view.set_active(true, cx);
        view.set_visible(false, cx);
        // Ask before layout so the worker can overlap the column's existing swap hold.
        view.refresh(window.scale_factor());
        view
    })
}

pub(super) fn answer(view: &Entity<font::FontView>, doc: &Json, cx: &mut App) -> bool {
    let reply = font_reply(doc);
    if !view.read(cx).owns(reply.id) {
        return false;
    }
    view.update(cx, |view, cx| view.answered(reply, cx));
    true
}

fn mounted(frame: &Frame) -> Option<&Entity<font::FontView>> {
    match &frame.mounted {
        Mounted::Doc(super::docs::Doc::Font(view)) => Some(view),
        _ => None,
    }
}

impl SelectionPreview {
    pub(super) fn suspend_drawn_font(&self, cx: &mut App) {
        if let Some(view) = self.drawn.as_ref().and_then(mounted) {
            view.update(cx, |view, cx| view.set_visible(false, cx));
        }
    }

    pub(super) fn sync_font(&self, palette: Theme, muted: Hsla, scale: f32, cx: &mut App) -> bool {
        let mut asked = false;
        let exposed = self.visible
            && !self.loading()
            && !matches!(
                self.refinement_mode,
                RefinementMode::Covered | RefinementMode::Navigating
            );
        // Quick Look can leave a strip of the settled column showing around its card.
        let restyle_drawn = self.visible
            && self.pending.is_none()
            && self.refinement_mode != RefinementMode::Navigating;
        for (frame, drawn) in [(self.pending.as_ref(), false), (self.drawn.as_ref(), true)] {
            let Some(view) = frame.and_then(mounted) else {
                continue;
            };
            view.update(cx, |view, cx| {
                view.set_visible(drawn && exposed, cx);
                // A held frame can still paint, but the pending frame owns the column's
                // request slot. Deactivate the old view so layout cannot send an ask either.
                let active = !drawn || restyle_drawn;
                if view.page.active != active {
                    view.set_active(active, cx);
                }
                if !active && !self.visible {
                    return;
                }
                let theme = font::Theme::for_face(
                    palette.foreground,
                    palette.background,
                    muted,
                    &self.face,
                );
                let metrics = font::Metrics::from(&self.face);
                view.restyle(theme, metrics, palette.code_inks, cx);
                let pending = view.page.pending;
                if active {
                    view.refresh(scale);
                }
                if view.page.pending != pending {
                    asked = true;
                    cx.notify();
                }
            });
        }
        asked
    }
}
