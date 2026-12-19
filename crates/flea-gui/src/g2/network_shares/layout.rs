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
        let widths = w.protocols.each_ref().map(|label| measure(label));
        let gaps = 4. * s;
        let room = (inner - gaps * (widths.len() - 1) as f32).max(0.);
        let total = widths.iter().sum::<f32>();
        let inset = ((room - total) / (2. * widths.len() as f32)).clamp(0., 10. * s);
        let mut x = pad;
        for (index, label) in w.protocols.iter().enumerate() {
            let selected = index == d.form.protocol as usize;
            let cw = widths[index] * (room / total.max(1.)).min(1.) + 2. * inset;
            let rect = Rect {
                x,
                y: 61. * s,
                w: cw,
                h: 30. * s,
            };
            out.control(Focus::Protocol(index), rect, selected, view);
            out.label(
                label,
                Rect {
                    x: x + inset,
                    w: (cw - 2. * inset).max(0.),
                    ..rect
                },
                if selected { p.foreground } else { p.muted },
                14.,
                false,
                window,
            );
            x += cw + gaps;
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
        let discover_w = if d.committed {
            0.
        } else {
            (measure(&w.discover) + 20. * s).min((inner * 0.5 - 9. * s).max(0.))
        };
        let room = (inner - 9. * s - discover_w - if d.committed { 0. } else { 9. * s }).max(0.);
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
        if !d.committed {
            out.button(
                Focus::Discover,
                Rect {
                    x: pad,
                    w: discover_w,
                    ..action_rect
                },
                &w.discover,
                view,
                window,
            );
        }
        out.provider_footer(view, button_y, card_w, window);
        out
    }
}

#[path = "form_fields.rs"]
mod form_fields;
