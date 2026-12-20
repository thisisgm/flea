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
        let position = origin + point(px(x), px(y));
        let position = point(window.pixel_snap(position.x), window.pixel_snap(position.y));
        let side = window.pixel_snap(px(side));
        let _ = window.paint_svg(
            Bounds::new(position, size(side, side)),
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
        if let Some(mut field) = drawn
            .card
            .and_then(|card| view.field_rect(Focus::Password, card.w))
            .filter(|_| view.model.form.protocol.credentials())
        {
            field.y -= view.scroll;
            let side = crate::controls::even_px(19. * s);
            let fill = if view.model.focus == Focus::Password {
                p.controls.field_focus
            } else {
                p.controls.field
            };
            let ink =
                crate::palette::on_ground(p.controls.control_ink, crate::palette::color(fill), 7.);
            mark(
                window,
                if view.model.reveal { "eye-off" } else { "eye" },
                field.x + field.w - (10. * s).round() - side,
                field.y + (field.h - side) / 2.,
                side,
                ink,
            );
        }
        if view.model.form.tls
            && view.model.form.protocol.tls_control()
            && let Some(card) = drawn.card
        {
            use super::layout::form_fields::{tls_box, tls_row};
            let rect = tls_box(tls_row(card.w, s), s);
            mark(
                window,
                "check",
                rect.x + 2. * s,
                rect.y + 2. * s - view.scroll,
                14. * s,
                p.controls.on_accent,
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
