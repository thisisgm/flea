use super::{Destination, FieldView};
use gpui::{div, prelude::*, px, Div, Entity, MouseButton, Pixels};

pub(crate) fn mount<V: FieldView>(
    view: Entity<V>,
    field: Div,
    typeface: &crate::list::Typeface,
) -> crate::leaf::Painted<crate::locale_geometry::Unmirrored> {
    mount_named(view, field, typeface, None)
}

pub(crate) fn mount_named<V: FieldView>(
    view: Entity<V>,
    field: Div,
    typeface: &crate::list::Typeface,
    label: Option<(String, bool)>,
) -> crate::leaf::Painted<crate::locale_geometry::Unmirrored> {
    mount_with_text_lift(view, field, typeface, label, None)
}

pub(crate) fn mount_centered<V: FieldView>(
    view: Entity<V>,
    field: Div,
    typeface: &crate::list::Typeface,
    label: Option<(String, bool)>,
) -> crate::leaf::Painted<crate::locale_geometry::Unmirrored> {
    mount_with_text_lift(
        view,
        field,
        typeface,
        label,
        Some(crate::controls::control_label_lift(typeface.body)),
    )
}

fn mount_with_text_lift<V: FieldView>(
    view: Entity<V>,
    field: Div,
    typeface: &crate::list::Typeface,
    label: Option<(String, bool)>,
    text_lift: Option<Pixels>,
) -> crate::leaf::Painted<crate::locale_geometry::Unmirrored> {
    let down = view.downgrade();
    let moved = view.downgrade();
    let menu = view.downgrade();
    let card =
        crate::path::text_menu::Slot::new(view.clone(), V::field_text_menu, V::field_menu_answer);
    // An editable line keeps its text, selection, caret and placeholder together in a mirrored window.
    crate::locale_geometry::unmirrored(
        field
            .id("op1-destination")
            .when_some(label, |field, (label, focused)| {
                field
                    .role(gpui::Role::TextInput)
                    .aria_label(label)
                    .when(focused, |field| field.aria_active_descendant())
            })
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                let _ = down.update(cx, |view, cx| view.field_press(event, window, cx));
            })
            .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                let _ = menu.update(cx, |view, cx| view.field_menu(event, window, cx));
            })
            .child(card)
            .on_mouse_move(move |event, window, cx| {
                let _ = moved.update(cx, |view, cx| view.field_drag(event, window, cx));
            })
            .child(
                div()
                    .debug_selector(|| "op1-destination".into())
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(Destination(view, typeface.clone(), text_lift)),
            ),
    )
}

/// The slot a card mounts its field in, showing the placeholder while the line is empty.
pub(crate) fn slot(value: &str, placeholder: &str, muted: gpui::Hsla) -> Div {
    slot_with_lift(value, placeholder, muted, px(0.))
}

pub(crate) fn slot_with_lift(
    value: &str,
    placeholder: &str,
    muted: gpui::Hsla,
    lift: Pixels,
) -> Div {
    div().relative().flex_1().min_w_0().h_full().when(
        value.is_empty() && !placeholder.is_empty(),
        |slot| {
            slot.child(
                div()
                    .absolute()
                    .left(px(1.))
                    .top_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .text_color(muted)
                    .pb(lift * 2.)
                    .child(placeholder.to_owned()),
            )
        },
    )
}
