//! Ctrl+V outside the chooser's text fields hands one pasted path to the typed-path route, which shows it and never answers; text that names nothing stays silent.
use super::Picker;
use crate::path::{pasted, peek_line, should_navigate};
use gpui::{App, ClipboardItem, Context, KeyDownEvent, Window};

impl Picker {
    /// Enter waits while a paste is being checked, so it never answers with the row drawn before it; any other key replaces the paste.
    pub(super) fn paste_key_waits(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let route = &self.browse.route;
        let checking = route.pasted && route.pending();
        if event.keystroke.key == "enter" && (route.reading.is_some() || checking) {
            return true;
        }
        self.drop_paste(cx);
        false
    }

    /// Ends a paste that has not landed; a typed line's own check stays.
    pub(super) fn drop_paste(&mut self, cx: &mut Context<Self>) {
        let route = &mut self.browse.route;
        route.reading = None;
        if std::mem::take(&mut route.pasted) {
            route.asked.clear();
            route.leaf.clear();
            route.select_only = false;
            self.finish_route_refresh(cx);
        }
    }

    // Everything but Filename that would take the keys, or the request, from the listing.
    pub(super) fn paste_blocked(&self, cx: &App) -> bool {
        let network = self.rail.network.as_ref();
        self.answered()
            || self.backend_unavailable()
            || self.accept_state().submitting()
            || self.folder_busy()
            || self.browse.refresh.is_some()
            || self.find.owner.typing()
            || self.search.owner.typing()
            || self.chrome.menu_view.is_some()
            || self.popup_menu.opened()
            || self.browse.path_view(cx).read(cx).editing()
            || network.is_some_and(|network| network.shares.read(cx).model.open)
    }

    fn naming(&self, window: &Window, cx: &App) -> bool {
        let field = self.browse.filename.as_ref();
        field.is_some_and(|field| field.read(cx).focus.is_focused(window))
    }

    // The folder drawn and its listing, which every open and refresh renews.
    fn paste_origin(&self, cx: &App) -> (String, u64) {
        let generation = self.browse.listing.read(cx).generation();
        (self.listing.location.clone(), generation)
    }

    pub(super) fn paste_path_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if event.prefer_character_input
            || !crate::window::input::paste_key(event)
            || self.naming(window, cx)
            || self.paste_blocked(cx)
        {
            return false;
        }
        let from = self.paste_origin(cx);
        // The first read of a new offer answers later, so a synchronous one would miss it.
        let read = cx.read_clipboard_async(gpui::ClipboardKind::Standard);
        self.browse.route.reading = Some(cx.spawn_in(window, async move |this, cx| {
            let item = read.await.ok().flatten();
            let _ = this.update_in(cx, |picker, window, cx| {
                picker.browse.route.reading = None;
                if let Some(item) = item
                    && !picker.naming(window, cx)
                    && !picker.paste_blocked(cx)
                    && picker.paste_origin(cx) == from
                {
                    picker.ask_pasted(&item, cx);
                }
            });
        }));
        true
    }

    fn ask_pasted(&mut self, item: &ClipboardItem, cx: &mut Context<Self>) {
        let current = &self.listing.location;
        let path = match pasted::offer(item) {
            // The path bar pastes a copied file as its path, so the chooser reads it as one too.
            pasted::Offer::File(path) => Some(path),
            pasted::Offer::Text(text) => pasted::target(&text, current, &self.browse.home),
            pasted::Offer::Image | pasted::Offer::Nothing => None,
        };
        let Some(path) = path.filter(|path| should_navigate(path, current, self.listing.failed))
        else {
            return;
        };
        self.send_listing(&peek_line(&path, 0, self.show_hidden()));
        let route = &mut self.browse.route;
        route.leaf.clear();
        route.pasted = true;
        route.asked = path;
        cx.notify();
    }
}
