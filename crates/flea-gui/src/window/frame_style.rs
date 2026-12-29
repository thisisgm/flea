//! Refresh every retained card palette from the same presentation roles.
use crate::{
    g2::{
        doc_preview::font,
        file_ops::palette::CardPalette,
        quick_look_overlay::{doc::View, Look},
    },
    list::{Palette, Typeface},
    palette::Theme,
    state::Shell,
};
use gpui::{Context, Window};

impl Shell {
    pub(crate) fn restyle_frames(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
        let palette = CardPalette::from_theme(&window.text_style(), theme, self.corner);
        if let Some(view) = &self.overlay {
            view.update(cx, |view, cx| {
                view.palette = palette;
                cx.notify();
            });
        }
        if let Some(view) = &self.output.view {
            let face = self.active_typeface();
            view.update(cx, |view, cx| {
                view.palette = palette;
                view.restyle_printers(&face, window);
                cx.notify();
            });
        }
        if let Some(network) = self.rail.as_ref().and_then(|join| join.network.as_ref()) {
            network
                .card
                .update(cx, |view, cx| view.set_palette(palette, cx));
            network
                .shares
                .update(cx, |view, cx| view.set_palette(palette, cx));
        }
        if let Some(view) = &self.settings.plugins.pane {
            let list = crate::list::Palette::inherited(&window.text_style(), theme);
            let tokens = crate::g2::plugin_settings::seam::Tokens::on_surface(&list, theme);
            let corner = self.corner;
            view.update(cx, |view, cx| view.set_tokens(tokens, corner, cx));
        }
        self.restyle_quick_look(window, cx);
        self.restyle_quick_look_font(&self.active_typeface(), Some(window), cx);
    }

    pub(super) fn restyle_quick_look_font(
        &self,
        face: &Typeface,
        window: Option<&Window>,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = self
            .quick_look
            .as_ref()
            .and_then(|host| host.view.read(cx).subject())
            .and_then(|subject| subject.body.doc())
            .and_then(|doc| match &doc.view {
                View::Font(view) => Some(view.clone()),
                _ => None,
            })
        else {
            return;
        };
        let current = view.read(cx);
        let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
        // A face change keeps the mounted card's caption ink.
        let muted = window.map_or(current.theme.muted, |window| {
            Palette::inherited(&window.text_style(), theme).caption(false)
        });
        let style = font::Theme::for_face(theme.foreground, theme.surface, muted, face, cx);
        let metrics = font::Metrics::from(face);
        if window.is_none()
            && current.theme.size_ratio == style.size_ratio
            && current.theme.terminal_px == style.terminal_px
            && current.metrics == metrics
        {
            return;
        }
        view.update(cx, |view, cx| {
            view.restyle(style, metrics, theme.code_inks, cx)
        });
    }

    // Opening Quick Look needs only its own card restyled, never the other retained cards.
    pub(crate) fn restyle_quick_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = &self.quick_look else {
            return;
        };
        let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
        let look = Look::of_text(&window.text_style(), theme).with_frames(
            crate::presentation::frames::Frames::from_palette(
                &crate::list::Palette::inherited(&window.text_style(), theme),
                self.corner,
            ),
        );
        let band = crate::window::title_band::band(window, cx);
        host.view.update(cx, |view, cx| {
            view.band = band;
            view.set_look(look, cx);
        });
    }
}
