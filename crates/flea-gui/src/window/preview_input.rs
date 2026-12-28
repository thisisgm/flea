//! Preview actions use the existing key resolver and the pane's retained generation; the preview family calls in here.
use super::selection_preview::{Mounted, Subject};
use crate::{state::Shell, window::input::ActionEvent};
use flea::jsondoc::Json;
use flea::ui_logic_doc_preview::viewer::Action;
use gpui::{Context, Window};

/// The preview keys that act on a shown preview only.
const QUIET: &[&str] = &[
    "previewPageForward",
    "previewPageBack",
    "factsToggle",
    "quickLookInfo",
    "loadPreview",
    "focusPreview",
    "zoomIn",
    "zoomOut",
    "expand",
];

impl Shell {
    pub(crate) fn toggle_selection_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Dual consumes the binding without changing any preview setting.
        if let Some((key, on)) = super::list_preview::toggle(&self.launch.settings.data, self.view)
        {
            let leaf = Json::Obj(vec![(key.into(), Json::Bool(!on))]);
            self.change_settings(Json::Obj(vec![("preview".into(), leaf)]), window, cx);
        }
    }

    /// Runs a resolved action on the side's preview and answers whether it ran or was kept quiet.
    pub(crate) fn selection_preview_action(
        &mut self,
        side: usize,
        event: &ActionEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.focus_side != side || self.input_blocked(cx) {
            return false;
        }
        if event.action == "togglePreview" {
            self.toggle_selection_preview(window, cx);
            return true;
        }
        // Focus.js:126-127 and the act() preview cases: with no shown preview these keys are quiet.
        let quiet = QUIET.contains(&event.action);
        let Some(host) = self.panes[side].as_ref().filter(|host| {
            !host.pane.busy()
                && !host.stopped
                && event.seat.listing == host.pane.held.listing as u64
        }) else {
            return quiet;
        };
        let Some(preview) = host.preview.clone().filter(|p| p.read(cx).visible) else {
            return quiet;
        };
        match event.action {
            "loadPreview" => {
                let subject = Subject::for_pane(host, self.view);
                preview.update(cx, |view, cx| view.follow(subject, false, true, window, cx))
            }
            "focusPreview" if !preview.read(cx).focus.is_focused(window) => {
                let view = preview.read(cx);
                if view.refinement_mode == super::selection_preview::RefinementMode::Empty {
                    return true;
                }
                let focus = view.focus.clone();
                window.focus(&focus, cx);
                self.keyboard.context = preview.read(cx).key_context();
            }
            // Ctrl+Tab in the preview hands the keyboard back to the listing, as Escape does (Focus.js focusPreview).
            "escape" | "focusPreview" if preview.read(cx).focus.is_focused(window) => {
                window.focus(&self.focus, cx);
                self.keyboard.context = flea::keys::Context::Listing;
            }
            "preview" if preview.read(cx).focus.is_focused(window) => {
                preview.update(cx, |view, cx| view.play_pause(window, cx))
            }
            "factsToggle" | "quickLookInfo" => {
                let full = self
                    .launch
                    .settings
                    .data
                    .get("previewFacts")
                    .and_then(Json::as_str)
                    == Some("full");
                let facts = if full { "compact" } else { "full" };
                let patch = Json::Obj(vec![("previewFacts".into(), Json::Str(facts.into()))]);
                self.change_settings(patch, window, cx);
                return true;
            }
            // e opens the column's PDF expanded; Escape from that mode returns to the listing.
            "expand" if column_pdf(&preview, cx).is_some() => {
                if !self.open_quick_look(side, window, cx) {
                    return false;
                }
                if !self.quick_look_open(cx) {
                    return true;
                }
                if let Some(look) = self.quick_look.as_mut() {
                    look.prior = flea::keys::Context::Listing;
                }
                if let Some(view) = self.quick_look.as_ref().map(|host| host.view.clone()) {
                    view.update(cx, |view, cx| view.set_expanded(true, cx));
                }
                return true;
            }
            // Focus.js:127: e expands a PDF only; on any other shown preview it is quiet, never refused (EY-518).
            "expand" => return true,
            // The focused column PDF: Return opens Quick Look, Up and Down scroll the pages (PreviewKeys.js columnPdfAction).
            "open" | "cursorDown" | "cursorUp"
                if preview.read(cx).focus.is_focused(window)
                    && column_pdf(&preview, cx).is_some() =>
            {
                if event.action == "open" {
                    return self.open_quick_look(side, window, cx);
                }
                let Some(action) = Action::from_name(event.action) else {
                    return false;
                };
                if let Some(pdf) = column_pdf(&preview, cx) {
                    pdf.update(cx, |pdf, cx| pdf.action(action, cx));
                }
            }
            "previewPageForward" | "previewPageBack" | "parent" | "pageForward" | "seekBack"
            | "seekForward" | "pageDown" | "pageUp"
                if matches!(event.action, "previewPageForward" | "previewPageBack")
                    || (preview.read(cx).focus.is_focused(window)
                        && (!matches!(event.action, "seekBack" | "seekForward")
                            || column_pdf(&preview, cx).is_some())) =>
            {
                let step = if matches!(
                    event.action,
                    "parent" | "previewPageBack" | "seekBack" | "pageUp"
                ) {
                    -1
                } else {
                    1
                };
                if let Some(pdf) = column_pdf(&preview, cx) {
                    pdf.update(cx, |pdf, cx| {
                        if matches!(
                            event.action,
                            "previewPageForward" | "previewPageBack" | "pageDown" | "pageUp"
                        ) {
                            pdf.page_viewport(step, cx);
                        } else {
                            pdf.turn(step, cx);
                        }
                    });
                }
            }
            // SelectionPreview.qml accepts every key: one the focused column cannot use is silent, never refused.
            _ => return preview.read(cx).focus.is_focused(window),
        }
        self.sync_selection_previews(window, cx);
        cx.notify();
        true
    }
}

/// The column's mounted PDF, which its page keys turn and its expand opens at.
pub(crate) fn column_pdf(
    preview: &gpui::Entity<super::selection_preview::SelectionPreview>,
    cx: &gpui::App,
) -> Option<gpui::Entity<crate::g2::doc_preview::PdfView>> {
    preview
        .read(cx)
        .mounted_kind()
        .and_then(|(_, mounted)| match mounted {
            Mounted::Pdf(pdf) => Some(pdf.clone()),
            _ => None,
        })
}
