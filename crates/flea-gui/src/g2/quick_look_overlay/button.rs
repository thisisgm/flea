//! Quick Look's Open With action.
use super::{
    look::{self, Look},
    Hit, QuickLook,
};
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, Context, MouseButton, Window};

pub fn open_with(
    ql: &QuickLook,
    look: &Look,
    is_held: bool,
    window: &mut Window,
    cx: &mut Context<QuickLook>,
) -> AnyElement {
    let label = ql.i18n.tr("preview.open_with");
    let style = window.text_style();
    let run = style.to_run(label.len());
    let advance = window
        .text_system()
        .layout_line(&label, px(ql.scale.body), &[run], None)
        .width;
    let width = (advance + px(2. * crate::controls::button_pad(ql.scale.body / 14.)))
        .max(px(crate::controls::HIT_MIN).max(ql.scale.px(look::SLOT_W)));
    let pressed = ql.pressed == Some(Hit::OpenWith);
    let focused = window.is_window_active() && !is_held && ql.focused == Some(Hit::OpenWith);
    let hovered = ql.hovered == Some(Hit::OpenWith);
    let paint = crate::controls::button_paint(
        look.controls,
        flea::ui_logic_file_ops::card::ButtonState {
            focused,
            hovered,
            pressed,
            ..Default::default()
        },
    );
    let corner = f32::from(look.control_corner);
    let plate = div()
        .debug_selector(|| "pv1-open-with-frame".into())
        .absolute()
        .inset_0()
        .rounded(px(crate::controls::control_radius(
            corner,
            crate::controls::Radius::Standard,
        )))
        .bg(paint.ground)
        .children(crate::controls::button_frame(&paint, corner));
    div()
        .id("pv1-open-with")
        .debug_selector(|| "pv1-open-with".into())
        .relative()
        .mt(ql.scale.px(look::GAP))
        .w(width)
        .h(px(crate::controls::button_height(ql.scale.body)))
        .flex()
        .items_center()
        .justify_center()
        .child(plate)
        .child(crate::controls::center_control_label(
            super::card::text(&label, ql.scale.body, paint.label),
            px(ql.scale.body),
        ))
        .when(!is_held, |button| {
            button
                .on_hover(cx.listener(|ql, hovered: &bool, _, cx| {
                    if !ql.is_open() {
                        return;
                    }
                    let now = hovered.then_some(Hit::OpenWith);
                    if ql.hovered != now {
                        ql.hovered = now;
                        cx.notify();
                    }
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|ql, _, _, cx| {
                        if !ql.is_open() {
                            return;
                        }
                        ql.pressed = Some(Hit::OpenWith);
                        cx.notify();
                    }),
                )
                .on_click(cx.listener(|ql, _: &ClickEvent, _, cx| {
                    ql.pressed = None;
                    if ql.held.is_none() {
                        ql.activate(Hit::OpenWith, cx);
                    }
                }))
        })
        .into_any_element()
}
