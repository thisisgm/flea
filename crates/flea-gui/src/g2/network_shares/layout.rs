//! Board geometry and content assembled only when the network card changes.
use super::drawing::{BoxPaint, Drawn, Rect, WIDTH};
use super::geometry::{button_top, card_pad, protocol_well_height, protocol_well_y};
use super::{dialog::Focus, view::NetworkView};
use crate::{
    controls::{self, Radius, SegmentMetrics, SegmentedTrack},
    g2::file_ops::palette::CardPalette,
};
use gpui::{px, TextRun, Window};

impl Drawn {
    pub(super) fn focus_row(&mut self, rect: Rect, p: CardPalette, focused: bool, hovered: bool) {
        let fill = crate::controls::row_wash(p.controls, focused, hovered);
        self.boxes.push(BoxPaint {
            field: None,
            rect,
            fill,
            border: fill.opacity(0.),
            radius: crate::controls::control_radius(p.radius, crate::controls::Radius::Standard),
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
        let colors = p.controls;
        let metrics = SegmentMetrics::scaled(s);
        let gaps = metrics.gap;
        let well_inset = metrics.inset;
        let count = w.protocols.len() as f32;
        let span = (inner - 2. * well_inset - gaps * (count - 1.)).max(0.);
        let boundary = |index: f32| (span * index / count).round();
        let well = Rect {
            x: pad,
            y: protocol_well_y(s),
            w: inner,
            h: protocol_well_height(s),
        };
        if window.is_window_active() && !d.busy() && matches!(d.focus, Focus::Protocol(_)) {
            let [top, right, bottom, left] = controls::focus_track_insets(s);
            out.focus_row(
                Rect {
                    x: well.x - left,
                    y: well.y - top - view.scroll,
                    w: well.w + left + right,
                    h: well.h + top + bottom,
                },
                p,
                true,
                false,
            );
            if let (Some(card), Some(body)) = (out.card, out.body()) {
                let y = well.y - top;
                out.boxes.last_mut().unwrap().clip = Some(Rect {
                    x: 0.,
                    y,
                    w: card.w,
                    h: (body.y + body.h - y).max(0.),
                });
            }
        }
        let body_start = (out.text.len(), out.boxes.len(), out.hits.len());
        out.boxes.push(BoxPaint {
            field: None,
            rect: well,
            fill: colors.segments.well,
            border: colors.segments.well.opacity(0.),
            border_width: 0.,
            radius: controls::control_radius(p.radius, Radius::Well(well_inset)),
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
            let (fill, ink) = SegmentedTrack::option_paint(
                colors,
                selected,
                !d.busy(),
                hovered,
                hovered && view.pressed == Some(focus),
            );
            let fill = fill.unwrap_or(colors.segments.well.opacity(0.));
            out.boxes.push(BoxPaint {
                field: None,
                rect,
                fill,
                border: fill.opacity(0.),
                border_width: 0.,
                radius: controls::control_radius(p.radius, Radius::Standard),
                square_leading: false,
                edge: None,
                clip: None,
            });
            let hit_h = well.h.max(metrics.hit_height());
            out.hits.push((
                focus,
                Rect {
                    y: rect.y - (hit_h - rect.h) / 2.,
                    h: hit_h,
                    ..rect
                },
            ));
            let text_w = segment_w.min(measure(label));
            let lift = f32::from(controls::control_label_lift(px(14. * s)));
            out.label(
                label,
                Rect {
                    x: x + (segment_w - text_w) / 2.,
                    w: text_w,
                    y: rect.y - lift,
                    ..rect
                },
                ink,
                14.,
                selected,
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
        let gap = (9. * s).round();
        let padding = 2. * controls::button_pad(s);
        let discover_w = if d.committed {
            0.
        } else {
            (measure(&w.discover).round() + padding).min((inner * 0.5 - gap).max(0.))
        };
        let discover_room = if d.committed { 0. } else { discover_w + gap };
        let room = (inner - gap - discover_room).max(0.);
        let cancel_w = (measure(&w.cancel).round() + padding)
            .max(controls::HIT_MIN)
            .min(room / 2.);
        let action_w = (measure(action) + padding)
            .max(controls::HIT_MIN)
            .min(room - cancel_w);
        let button_height = controls::button_height(14. * s);
        let button_y = button_top(card_h, s);
        let action_rect = Rect {
            x: card_w - pad - action_w,
            y: button_y,
            w: action_w,
            h: button_height,
        };
        let cancel_rect = Rect {
            x: action_rect.x - gap - cancel_w,
            w: cancel_w,
            ..action_rect
        };
        for (focus, rect, text) in [
            (Focus::Cancel, cancel_rect, w.cancel.as_str()),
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
        out
    }
}

#[path = "form_fields.rs"]
pub(super) mod form_fields;
