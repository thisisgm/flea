//! Small form marks use the shared monochrome atlas and the same body clip as their fields.
use super::{dialog::Focus, drawing::Drawn, view::NetworkView};
use crate::g2::{context_menus::glyphs, file_ops::palette::CardPalette};
use gpui::{point, px, size, App, Bounds, Pixels, Point, SharedString, Window};

/// The mark's key and SVG document, with the cut switched like the menu's.
pub(crate) fn svg(name: &str) -> (SharedString, &'static [u8]) {
    if name == "alert" {
        let (key, data) = crate::g2::file_ops::glyph::ALERT;
        crate::glyph_cut::styled(key, data)
    } else {
        glyphs::mark(name)
    }
}

pub(super) fn paint(
    view: &NetworkView,
    drawn: &Drawn,
    origin: Point<Pixels>,
    p: &CardPalette,
    window: &mut Window,
    cx: &App,
) {
    let Some(body) = drawn.body() else {
        return;
    };
    let clip = Bounds::new(
        origin + point(px(body.x), px(body.y)),
        size(px(body.w), px(body.h)),
    );
    let mark = |window: &mut Window, name, x, y, side, ink| {
        let (key, data) = svg(name);
        let _ = window.paint_svg(
            Bounds::new(origin + point(px(x), px(y)), size(px(side), px(side))),
            key,
            Some(data),
            gpui::TransformationMatrix::unit(),
            ink,
            cx,
        );
    };
    let s = view.scale;
    let alert = view
        .model
        .status
        .is_some_and(|key| key != super::mount::GUEST_EMPTY);
    if let Some(top) = drawn.status_y.filter(|_| alert) {
        mark(
            window,
            "alert",
            17. * s,
            top + 3. * s,
            12. * s,
            p.error_on_surface,
        );
    }
    window.with_content_mask(Some(gpui::ContentMask { bounds: clip }), |window| {
        if let Some((_, rect)) = drawn
            .hits
            .iter()
            .find(|(focus, r)| *focus == Focus::Eye && r.h > 0.)
        {
            mark(
                window,
                "eye",
                rect.x + 10.5 * s,
                rect.y + 8.5 * s,
                13. * s,
                if view.model.reveal {
                    p.accent
                } else {
                    p.muted_frame
                },
            );
        }
        if view.model.form.tls && view.model.form.protocol.tls_control() {
            mark(
                window,
                "check",
                19. * s,
                489. * s - view.scroll,
                14. * s,
                p.surface,
            );
        }
        if alert && drawn.status_y.is_none() {
            mark(
                window,
                "alert",
                17. * s,
                547. * s - view.scroll,
                12. * s,
                p.error_on_surface,
            );
        }
    });
}
