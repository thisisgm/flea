//! The chooser's status bar: what is checked or said on the left, the keys on the right (PickerWindow.qml status).
use super::drawn::Slot;
use super::size::Size;
use super::view::{GAP, SIDE};
use super::Picker;
use crate::list::{Palette, Typeface};
use gpui::{div, prelude::*, px, Div, Hsla, SharedString, Window};

impl Picker {
    pub fn hints(&self) -> SharedString {
        if self.backend_unavailable() {
            self.labels.hints_unavailable.clone()
        } else if self.chrome.folder.is_some() {
            // New Folder's card holds the keyboard, so enter and esc act on it (0401-picker-new-folder).
            self.labels.hints_folder.clone()
        } else if self.find.holds_query() || self.search.active() {
            // While a query or search stands, esc clears it, so the hint says so (picker-filter board).
            self.labels.hints_filtered.clone()
        } else {
            self.labels.hints.clone()
        }
    }

    fn footer_status(&self) -> Option<String> {
        if self.marks_allowed() && (!self.search.live() || !self.marks.is_empty()) {
            return Some(self.selection_status());
        }
        if self.search.live() {
            let (status, _) =
                crate::g2::file_search::Search::status(&self.search.owner, &self.locale.catalog);
            if !status.is_empty() {
                return Some(status);
            }
        }
        None
    }

    // PickerWindow.qml's statusHints: its own width until the message, held to at most half the bar, needs the room.
    fn hints_width(
        &self,
        message: Option<&super::picker::Message>,
        window: &Window,
        face: &Typeface,
        size: Size,
    ) -> f32 {
        let said = match message {
            Some(message) => message.text.clone(),
            None => self.footer_status().map(Into::into).unwrap_or_default(),
        };
        let hints = super::answers::shaped_width(window, &face.font, self.hints(), size.caption);
        let said = super::answers::shaped_width(window, &face.font, said, size.caption);
        let bar = f32::from(window.viewport_size().width);
        hints.min((bar - 2. * size.len(SIDE) - size.len(GAP) - said.min(bar / 2.)).max(0.))
    }

    pub(super) fn footer(
        &self,
        palette: &Palette,
        theme: crate::palette::Theme,
        rule: Hsla,
        window: &Window,
        face: &Typeface,
        size: Size,
    ) -> Div {
        let message = self.message.clone();
        let hints_width = self.hints_width(message.as_ref(), window, face, size);
        div()
            .debug_selector(|| "picker-status-band".into())
            .relative()
            .children(self.drawn.probe(Slot::Footer, [1., 0., 0., 0.]))
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .h(size.bar)
            .px(size.px(SIDE))
            .text_size(px(size.caption))
            .text_color(palette.foreground)
            .bg(theme.surface)
            .border_t_1()
            .border_color(rule)
            .child(
                div()
                    .debug_selector(|| "picker-status-message".into())
                    .flex_1()
                    .min_w_0()
                    .mr(size.px(GAP))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .when(
                        message.as_ref().is_some_and(|message| message.error),
                        |view| view.text_color(theme.error_on_surface),
                    )
                    .children(message.as_ref().map(|message| message.text.clone()))
                    // v0.3.12's footer says what is checked where marks are allowed, or live search status.
                    .when(message.is_none(), |view| {
                        view.children(self.footer_status().map(|status| {
                            div()
                                .debug_selector(|| "picker-selection-status".into())
                                .child(status)
                        }))
                    }),
            )
            .child(
                div()
                    .debug_selector(|| "picker-status-hints".into())
                    .flex_none()
                    .w(px(hints_width))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(self.hints()),
            )
    }
}
