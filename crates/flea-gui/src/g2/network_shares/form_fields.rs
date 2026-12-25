//! The form uses the same scaled rectangles for controls, text, selection and hits.
use super::*;
use flea::ui_logic_network_shares::form::Protocol;

pub(in crate::g2::network_shares) fn tls_row(width: f32, scale: f32) -> Rect {
    Rect {
        x: 17. * scale,
        y: 481. * scale,
        w: (width - 34. * scale).max(0.),
        h: 30. * scale,
    }
}

pub(in crate::g2::network_shares) fn check_box(row: Rect, scale: f32) -> Rect {
    Rect {
        x: row.x + 8. * scale,
        y: row.y + 6. * scale,
        w: 18. * scale,
        h: 18. * scale,
    }
}

impl Drawn {
    pub(super) fn fields(&mut self, view: &NetworkView, width: f32, window: &Window) {
        let p = view.palette;
        let d = &view.model;
        let w = &view.words;
        let s = view.scale;
        let derived_name = view.derived_name();
        let fields = [
            (Focus::Label, &d.form.label),
            (Focus::Host, &d.form.host),
            (Focus::Port, &d.form.port),
            (Focus::Path, &d.form.path),
            (Focus::Domain, &d.form.domain),
            (Focus::User, &d.form.user),
        ];
        let ring = d.ring();
        for (index, (focus, value)) in fields.into_iter().enumerate() {
            if !ring.contains(&focus) {
                continue;
            }
            let label = match (focus, d.form.protocol) {
                (Focus::Path, Protocol::Nfs) => &w.export,
                (Focus::Path, protocol) if protocol != Protocol::Smb => &w.path,
                _ => &w.fields[index],
            };
            let rect = view.field_rect(focus, width).unwrap();
            self.caption(label, rect, view, window);
            self.control(focus, rect, view, window.is_window_active());
            let (text, ink) =
                if value.is_empty() && focus == Focus::Label && d.focus != Focus::Label {
                    (&derived_name, p.foreground)
                } else if value.is_empty() && focus == Focus::Host {
                    (&w.host_hint, p.controls.control_ink)
                } else {
                    (value, p.foreground)
                };
            self.label(
                text,
                Rect {
                    x: rect.x + 10. * s,
                    w: (rect.w - 20. * s).max(0.),
                    ..rect
                },
                ink,
                14.,
                false,
                window,
            );
            self.caret(focus, rect, view);
        }
        let (hint, hint_rect) = if d.form.protocol.credentials() {
            let rect = view.field_rect(Focus::Password, width).unwrap();
            self.caption(&w.fields[6], rect, view, window);
            self.control(Focus::Password, rect, view, window.is_window_active());
            let eye = crate::g2::network_shares::marks::eye_rect(rect, s);
            let mask = if d.reveal {
                String::from_utf8_lossy(d.password.expose()).into_owned()
            } else {
                "•".repeat(d.password.chars())
            };
            self.label(
                &mask,
                Rect {
                    x: rect.x + 10. * s,
                    w: (rect.w - eye.w - 10. * s).max(0.),
                    ..rect
                },
                p.foreground,
                14.,
                false,
                window,
            );
            self.caret(Focus::Password, rect, view);
            if !d.busy() && !d.committed {
                self.hits.push((Focus::Eye, eye));
            }
            if d.offers_remember() {
                self.check_row(
                    Focus::Remember,
                    view.remember_row(rect),
                    d.remember,
                    &w.remember,
                    view,
                    window,
                );
            }
            (view.password_note(), view.password_hint(rect))
        } else {
            (
                w.nfs_hint.as_str(),
                Rect {
                    x: 17. * s,
                    y: 298. * s,
                    w: (width - 34. * s).max(0.),
                    h: 18. * s,
                },
            )
        };
        self.label(hint, hint_rect, p.controls.muted, 12., false, window);
        if d.form.protocol.tls_control() {
            self.check_row(
                Focus::Tls,
                tls_row(width, s),
                d.form.tls,
                &w.tls,
                view,
                window,
            );
        }
    }

    fn check_row(
        &mut self,
        focus: Focus,
        rect: Rect,
        checked: bool,
        label: &str,
        view: &NetworkView,
        window: &Window,
    ) {
        let (p, d, s) = (view.palette, &view.model, view.scale);
        let focused = window.is_window_active() && !d.busy() && d.focus == focus;
        let colors = p.controls;
        self.hits.push((
            focus,
            Rect {
                h: rect.h.max(crate::controls::HIT_MIN),
                ..rect
            },
        ));
        self.focus_row(rect, p, focused, !d.busy() && view.hovered == Some(focus));
        self.boxes.push(BoxPaint {
            field: None,
            rect: check_box(rect, s),
            fill: crate::controls::checkbox_fill(colors, checked),
            border: colors.off,
            radius: crate::controls::control_radius(p.radius, crate::controls::Radius::Small),
            border_width: if checked { 0. } else { 2. },
            square_leading: false,
            edge: None,
            clip: None,
        });
        self.label(
            label,
            Rect {
                x: rect.x + 35. * s,
                w: (rect.w - 35. * s).max(0.),
                ..rect
            },
            if focused { colors.bright } else { p.foreground },
            14.,
            false,
            window,
        );
    }

    fn caption(&mut self, label: &str, rect: Rect, view: &NetworkView, window: &Window) {
        self.label(
            label,
            Rect {
                y: rect.y - 19. * view.scale,
                h: 14. * view.scale,
                ..rect
            },
            view.palette.controls.muted,
            12.,
            false,
            window,
        );
    }
}
