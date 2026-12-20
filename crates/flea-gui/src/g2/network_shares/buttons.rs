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
            focused: view.model.focus == focus,
            disabled: view.model.saving || (focus != Focus::Cancel && view.model.connecting),
            hovered: view.hovered == Some(focus),
            pressed: view.pressed == Some(focus) && view.hovered == Some(focus),
            ..Default::default()
        };
        let look = crate::controls::button_paint(p.controls, state);
        let outline = look.edge.filter(|_| state.primary);
        let border_width = if outline.is_some() {
            crate::controls::EDGE
        } else if look.bezel.is_some() {
            1.
        } else {
            0.
        };
        let opacity = if state.disabled { 0.55 } else { 1. };
        self.hits.push((focus, rect));
        self.boxes.push(BoxPaint {
            field: None,
            rect,
            fill: look.ground.opacity(opacity),
            border: outline.or(look.bezel).unwrap_or(look.ground.opacity(0.)),
            border_width,
            radius: crate::controls::radius(p.radius, 5.),
            square_leading: !state.primary,
            edge: look.edge.filter(|_| !state.primary),
            clip: None,
        });
        let weight = if state.primary {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        };
        let pad = 10. * self.scale;
        let clip = Rect {
            x: rect.x + pad,
            w: (rect.w - 2. * pad).max(0.),
            ..rect
        };
        self.label_weight(
            text,
            clip,
            look.label.opacity(opacity),
            (14., weight),
            window,
        );
        if state.primary
            && let Some(label) = self.text.last_mut()
        {
            let room = clip.w - label.run.line().width.as_f32();
            label.rect.x += (room / 2.).max(0.);
            label.clip = Some(clip);
        }
    }
}
