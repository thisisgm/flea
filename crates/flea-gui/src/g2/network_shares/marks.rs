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
    let Some(body) = drawn.shown else {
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
            let side = crate::controls::even_px(16. * s);
            let eye = eye_rect(field, s);
            let focused = window.is_window_active()
                && view.model.focus == Focus::Eye
                && drawn.hits.iter().any(|(focus, _)| *focus == Focus::Eye);
            let ink = if focused {
                let state = flea::ui_logic_file_ops::card::ButtonState {
                    focused,
                    hovered: view.hovered == Some(Focus::Eye),
                    pressed: view.model.reveal,
                    ..Default::default()
                };
                let paint = crate::controls::button_paint(p.controls, state);
                let bounds = eye.bounds() + origin;
                let radius =
                    crate::controls::control_radius(p.radius, crate::controls::Radius::Standard);
                window.paint_quad(gpui::quad(
                    bounds,
                    px(radius),
                    paint.ground,
                    px(0.),
                    paint.ground.opacity(0.),
                    gpui::BorderStyle::Solid,
                ));
                paint.label
            } else {
                let fill = if window.is_window_active() && view.model.focus == Focus::Password {
                    p.controls.field_focus
                } else {
                    p.controls.field
                };
                crate::palette::on_ground(p.controls.control_ink, crate::palette::color(fill), 7.)
            };
            mark(
                window,
                if view.model.reveal { "eye-off" } else { "eye" },
                eye.x + (eye.w - side) / 2.,
                field.y + (field.h - side) / 2.,
                side,
                ink,
            );
        }
        use super::layout::form_fields::{check_box, tls_row};
        let d = &view.model;
        let tls = drawn
            .card
            .filter(|_| d.form.tls && d.form.protocol.tls_control())
            .map(|card| tls_row(card.w, s));
        let remember = drawn
            .card
            .filter(|_| d.remember && d.offers_remember())
            .and_then(|card| view.field_rect(Focus::Password, card.w))
            .map(|field| view.remember_row(field));
        if let Some(row) = tls.or(remember) {
            let rect = check_box(row, s);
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
                (547. + view.remember_growth()) * s - view.scroll,
                12. * s,
                p.error_on_surface,
            );
        }
    });
}

pub(super) fn eye_rect(field: super::drawing::Rect, scale: f32) -> super::drawing::Rect {
    let width = (44. * scale).max(crate::controls::HIT_MIN).min(field.w);
    super::drawing::Rect {
        x: field.x + field.w - width,
        w: width,
        ..field.with_hit_height()
    }
}
