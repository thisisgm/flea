//! Connect and Cancel use the shared dialog button fills and focus ink.
use super::{
    dialog::Focus,
    drawing::{BoxPaint, Drawn, Rect},
    view::NetworkView,
};
use flea::ui_logic_file_ops::card::ButtonState;
use gpui::{FontWeight, Window};

impl Drawn {
    pub(super) fn button(
        &mut self,
        focus: Focus,
        rect: Rect,
        text: &str,
        view: &NetworkView,
        window: &Window,
    ) {
        let p = view.palette;
        let state = ButtonState {
            primary: focus == Focus::Connect,
            focused: window.is_window_active() && view.model.focus == focus,
            disabled: view.model.saving || (focus != Focus::Cancel && view.model.connecting),
            hovered: view.hovered == Some(focus),
            pressed: view.pressed == Some(focus) && view.hovered == Some(focus),
            ..Default::default()
        };
        let look = crate::controls::button_paint(p.controls, state);
        let clear = look.ground.opacity(0.);
        let radius = crate::controls::control_radius(p.radius, crate::controls::Radius::Standard);
        let (border, border_width) = look
            .frame(p.radius)
            .map_or((clear, 0.), |(ink, width, _, _)| (ink, width));
        let hit = Rect {
            h: rect
                .h
                .max(crate::controls::HIT_MIN)
                .min(self.body_height - rect.y),
            ..rect
        };
        if hit.has_pointer_room() {
            self.hits.push((focus, hit));
        }
        self.boxes.push(BoxPaint {
            field: None,
            rect,
            fill: look.ground,
            border,
            border_width,
            radius,
            square_leading: false,
            edge: None,
            clip: None,
        });
        let weight = if state.primary {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        };
        let pad = crate::controls::button_pad(self.scale);
        let clip = Rect {
            x: rect.x + pad,
            w: (rect.w - 2. * pad).max(0.),
            ..rect
        };
        let lift = crate::controls::control_label_lift(gpui::px(14. * self.scale));
        self.label_weight(
            text,
            Rect {
                y: clip.y - f32::from(lift),
                ..clip
            },
            look.label,
            (14., weight),
            window,
        );
        if let Some(label) = self.text.last_mut() {
            let room = clip.w - label.run.line().width.as_f32();
            label.rect.x += (room / 2.).max(0.);
            label.clip = Some(clip);
        }
    }
}
