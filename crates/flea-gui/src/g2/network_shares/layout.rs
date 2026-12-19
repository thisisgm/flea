//! Board geometry and content assembled only when the network card changes.
use super::drawing::{BoxPaint, Drawn, Rect, WIDTH};
use super::geometry::{button_top, card_pad, field_height, protocol_well_height, protocol_well_y};
use super::{dialog::Focus, view::NetworkView};
use crate::g2::file_ops::palette::CardPalette;
use gpui::{px, TextRun, Window};

impl Drawn {
    pub(super) fn focus_row(&mut self, rect: Rect, p: CardPalette, focused: bool, hovered: bool) {
        let fill = crate::controls::row_wash(p.controls, focused, hovered);
        self.boxes.push(BoxPaint {
            field: None,
            rect,
            fill,
            border: fill.opacity(0.),
            radius: crate::controls::radius(p.radius, 5.),
            border_width: 0.,
            square_leading: true,
            edge: focused.then_some(p.controls.focus),
            clip: None,
        });
    }

    pub fn build(view: &NetworkView, width: f32, height: f32, window: &Window) -> Self {
        let p = view.palette;
        let d = &view.model;
        let w = &view.words;
        let s = view.scale;
        let pad = card_pad(s);
        let card_w = (WIDTH * s).round().min((width - 16.).floor().max(0.));
        let card_h = view.body_height(height);
        let inner = (card_w - 2. * pad).max(0.);
        let mut out = Self {
            scale: s,
            tracking: w.tracking * s,
            revision: view.revision,
            body_height: card_h,
            status_y: view.pinned_status(card_h),
            origin: (
                ((width - card_w) / 2.).round(),
                ((height - card_h) / 2.).round(),
            ),
            card: Some(Rect {
                x: 0.,
                y: 0.,
                w: card_w,
                h: card_h,
            }),
            ..Self::default()
        };
        out.boxes.push(BoxPaint {
            field: None,
            rect: out.card.unwrap(),
            fill: p.surface,
            border: p.muted_frame,
            radius: p.radius,
            border_width: 1.,
            square_leading: false,
            edge: None,
            clip: None,
        });
        out.label(
            view.dialog_title(),
            Rect {
                x: pad,
                y: pad,
                w: (inner - 45. * s).max(0.),
                h: 20. * s,
            },
            p.foreground,
            16.,
            true,
            window,
        );
        out.label(
            &w.escape,
            Rect {
                x: card_w - 39. * s,
                y: pad,
                w: 24. * s,
                h: 20. * s,
            },
            p.controls.muted,
            12.,
            false,
            window,
        );
        out.boxes.push(BoxPaint {
            field: None,
            rect: Rect {
                x: pad,
                y: 48. * s,
                w: inner,
                h: 1.,
            },
            fill: p.muted_frame.opacity(0.4),
            border: p.muted_frame.opacity(0.),
            radius: 0.,
            border_width: 1.,
            square_leading: false,
            edge: None,
            clip: None,
        });
        let measure = |label: &str| {
            let run = TextRun {
                len: label.len(),
                font: window.text_style().font(),
                color: p.foreground,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line = window
                .text_system()
                .layout_line(label, px(14. * s), &[run], None);
            f32::from(line.width)
        };
        let body_start = (out.text.len(), out.boxes.len(), out.hits.len());
        let colors = p.controls;
        let gaps = (2. * s).round();
        let well_inset = 3.;
        let count = w.protocols.len() as f32;
        let span = (inner - 2. * well_inset - gaps * (count - 1.)).max(0.);
        let boundary = |index: f32| (span * index / count).round();
        let well = Rect {
            x: pad,
            y: protocol_well_y(s),
            w: inner,
            h: protocol_well_height(s),
        };
        out.boxes.push(BoxPaint {
            field: None,
            rect: well,
            fill: colors.well,
            border: colors.well.opacity(0.),
            border_width: 0.,
            radius: p.radius,
            square_leading: false,
            edge: None,
            clip: None,
        });
        for (index, label) in w.protocols.iter().enumerate() {
            let focus = Focus::Protocol(index);
            let selected = index == d.form.protocol as usize;
            let at = index as f32;
            let x = well.x + well_inset + boundary(at) + gaps * at;
            let segment_w = boundary(at + 1.) - boundary(at);
            let rect = Rect {
                x,
                y: well.y + well_inset,
                w: segment_w,
                h: well.h - 2. * well_inset,
            };
            let hovered = !d.busy() && view.hovered == Some(focus);
            let focused = !d.busy() && d.focus == focus;
            let (fill, ink) = if hovered && view.pressed == Some(focus) {
                (colors.secondary[2], colors.bright)
            } else if selected {
                (colors.pill, colors.pill_ink)
            } else if hovered {
                (colors.hover_fill, colors.hover_ink)
            } else {
                (colors.well.opacity(0.), colors.idle)
            };
            out.boxes.push(BoxPaint {
                field: None,
                rect,
                fill,
                border: fill.opacity(0.),
                border_width: 0.,
                radius: (p.radius - 3.).max(0.),
                square_leading: false,
                edge: focused.then(|| {
                    crate::palette::control_ink(
                        if fill.a == 0. { colors.well } else { fill },
                        colors.focus,
                    )
                }),
                clip: None,
            });
            if selected {
                out.boxes.push(BoxPaint {
                    field: None,
                    rect: Rect {
                        x: x + 5.,
                        y: rect.y + rect.h - crate::controls::EDGE,
                        w: (rect.w - 10.).max(0.),
                        h: crate::controls::EDGE,
                    },
                    fill: ink,
                    border: ink.opacity(0.),
                    border_width: 0.,
                    radius: 0.,
                    square_leading: false,
                    edge: None,
                    clip: None,
                });
            }
            out.hits.push((
                focus,
                Rect {
                    y: well.y,
                    h: well.h,
                    ..rect
                },
            ));
            let text_w = segment_w.min(measure(label));
            out.label(
                label,
                Rect {
                    x: x + (segment_w - text_w) / 2.,
                    w: text_w,
                    ..rect
                },
                ink,
                14.,
                false,
                window,
            );
        }
        out.fields(view, card_w, window);
        if let Some(uri) = d.form.uri() {
            let line = w.mounts_as.replace("%1", &uri);
            out.label(
                &line,
                Rect {
                    x: pad,
                    y: 523. * s,
                    w: inner,
                    h: 18. * s,
                },
                p.controls.muted,
                12.,
                false,
                window,
            );
            // The board draws the address in the foreground after the muted words.
            if let Some(at) = w.mounts_as.find("%1") {
                out.ink_piece(at..at + uri.len(), p.foreground);
            }
        }
        if out.status_y.is_none() {
            out.layout_status(view, window);
        }
        out.fit_body(body_start, view.scroll);
        if out.status_y.is_some() {
            out.layout_status(view, window);
        }
        let action = view.action_label();
        let room = (inner - 9. * s).max(0.);
        let cancel_w =
            (measure(&w.cancel).round() + crate::controls::even_px(20. * s)).min(room / 2.);
        let action_w = (measure(action) + 20. * s).min(room - cancel_w);
        let button_height = field_height(s);
        let button_y = button_top(card_h, s);
        let action_rect = Rect {
            x: card_w - pad - action_w,
            y: button_y,
            w: action_w,
            h: button_height,
        };
        let cancel_rect = Rect {
            x: action_rect.x - 9. * s - cancel_w,
            w: cancel_w,
            ..action_rect
        };
        for (focus, rect, text) in [
            (Focus::Cancel, cancel_rect, w.cancel.as_str()),
            (Focus::Connect, action_rect, action),
        ] {
            out.button(focus, rect, text, view, window);
        }
        out
    }
}

#[path = "form_fields.rs"]
pub(super) mod form_fields;
