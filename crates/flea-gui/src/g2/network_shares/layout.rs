//! Board geometry and content assembled only when the network card changes.
use super::drawing::{BoxPaint, Drawn, Rect, WIDTH};
use super::{dialog::Focus, view::NetworkView};
use gpui::{px, TextRun, Window};

impl Drawn {
    pub fn build(view: &NetworkView, width: f32, height: f32, window: &Window) -> Self {
        let p = view.palette;
        let d = &view.model;
        let w = &view.words;
        let s = view.scale;
        let pad = 17. * s;
        let card_w = (WIDTH * s).min((width - 16.).max(0.));
        let card_h = view.frame_height(height);
        let body_h = (card_h - view.footer_height()).max(0.);
        let inner = (card_w - 2. * pad).max(0.);
        let mut out = Self {
            scale: s,
            tracking: w.tracking * s,
            revision: view.revision,
            body_height: body_h,
            status_y: view.pinned_status(body_h),
            origin: ((width - card_w) / 2., (height - card_h) / 2.),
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
            edge: None,
            clip: None,
        });
        out.label(
            if d.failed_connect {
                &w.failed_title
            } else if d.retry {
                &w.retry_title
            } else {
                &w.title
            },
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
            p.muted,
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
        let widths = w.protocols.each_ref().map(|label| measure(label));
        let gaps = 2.;
        let room = (inner - 6. - gaps * (widths.len() - 1) as f32).max(0.);
        let total = widths.iter().sum::<f32>();
        let inset = ((room - total) / (2. * widths.len() as f32)).clamp(0., 9.);
        let squeeze = (room / total.max(1.)).min(1.);
        let well = Rect {
            x: pad,
            y: 61. * s,
            w: total * squeeze + (2. * inset + gaps) * widths.len() as f32 - gaps + 6.,
            h: 30. * s,
        };
        out.boxes.push(BoxPaint {
            field: None,
            rect: well,
            fill: colors.well,
            border: colors.well.opacity(0.),
            border_width: 0.,
            radius: p.radius,
            edge: matches!(d.focus, Focus::Protocol(_)).then_some(colors.focus),
            clip: None,
        });
        let mut x = pad + 3.;
        for (index, label) in w.protocols.iter().enumerate() {
            let focus = Focus::Protocol(index);
            let selected = index == d.form.protocol as usize;
            let w = widths[index] * squeeze + 2. * inset;
            let rect = Rect {
                x,
                y: well.y + 3.,
                w,
                h: well.h - 6.,
            };
            let hovered = view.hovered == Some(focus);
            let fill = if selected {
                colors.pill
            } else {
                colors.fg.opacity(if hovered {
                    crate::controls::ROW_HOVER
                } else {
                    0.
                })
            };
            out.boxes.push(BoxPaint {
                field: None,
                rect,
                fill,
                border: fill.opacity(0.),
                border_width: 0.,
                radius: (p.radius - 3.).max(0.),
                edge: None,
                clip: None,
            });
            out.hits.push((
                focus,
                Rect {
                    y: well.y,
                    h: well.h,
                    ..rect
                },
            ));
            out.label(
                label,
                Rect {
                    x: x + inset,
                    w: (w - 2. * inset).max(0.),
                    ..rect
                },
                if selected {
                    colors.pill_ink
                } else if hovered {
                    colors.fg
                } else {
                    colors.idle
                },
                14.,
                false,
                window,
            );
            x += w + gaps;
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
                p.muted,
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
        let action = if d.committed {
            &w.close
        } else if d.saving {
            &w.saving
        } else if d.connecting {
            &w.connecting
        } else if d.retry {
            &w.retry
        } else {
            &w.connect
        };
        let room = (inner - 9. * s).max(0.);
        let cancel_w = (measure(&w.cancel) + 20. * s).min(room / 2.);
        let action_w = (measure(action) + 20. * s).min(room - cancel_w);
        let button_y = body_h - 47. * s;
        let action_rect = Rect {
            x: card_w - pad - action_w,
            y: button_y,
            w: action_w,
            h: 30. * s,
        };
        let cancel_rect = Rect {
            x: action_rect.x - 9. * s - cancel_w,
            w: cancel_w,
            ..action_rect
        };
        for (focus, rect, text) in [
            (Focus::Cancel, cancel_rect, &w.cancel),
            (Focus::Connect, action_rect, action),
        ] {
            out.button(focus, rect, text, view, window);
        }
        out.provider_footer(view, button_y, card_w, window);
        out
    }
}

#[path = "form_fields.rs"]
mod form_fields;
