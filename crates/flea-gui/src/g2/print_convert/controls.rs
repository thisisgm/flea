//! The existing card button grammar, checkboxes and named fields, with no local palette.
use super::{host::OutputView, model::Focus};
use crate::g2::file_ops::glyph::{Glyph, Tracked};
use flea::ui_logic_file_ops::card::ButtonState;
use gpui::{div, prelude::*, px, Context, Div, ElementId, MouseButton, SharedString, Stateful};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Field(Focus),
    Choice(Focus, usize),
    Check(Focus),
    Image(usize),
    Cancel,
    Submit,
}

impl Control {
    pub(super) fn code(self) -> u64 {
        match self {
            Self::Field(f) => 100 + f as u64,
            Self::Choice(f, i) => 1000 + f as u64 * 300 + i as u64,
            Self::Check(f) => 10000 + f as u64,
            Self::Image(i) => 11000 + i as u64,
            Self::Cancel => 12000,
            Self::Submit => 12001,
        }
    }
}

pub fn wire(
    view: &OutputView,
    control: Control,
    enabled: bool,
    element: Div,
    cx: &mut Context<OutputView>,
) -> Stateful<Div> {
    let element = view
        .observed
        .probe
        .attach(element, format!("control:{}", control.code()));
    let element = view.body_scroll.observe(control, element);
    let out = element.id(ElementId::NamedInteger(
        SharedString::new_static("op4-control"),
        control.code(),
    ));
    if !enabled {
        return out;
    }
    out.cursor(gpui::CursorStyle::Arrow)
        .on_hover(cx.listener(move |view, hovered: &bool, _, cx| {
            view.hovered = if *hovered {
                Some(control)
            } else {
                view.hovered.filter(|h| *h != control)
            };
            cx.notify();
        }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |view, _, _, cx| {
                view.pressed = Some(control);
                view.motion = Some((control, true, cx.background_executor().now()));
                if let Control::Image(i) = control {
                    view.dragging = Some(i);
                }
                cx.notify();
            }),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(move |view, _, _, cx| {
                if let (Some(from), Control::Image(to)) = (view.dragging.take(), control) {
                    view.model.move_image(from, to, &view.catalog);
                }
                view.pressed = None;
                view.motion = Some((control, false, cx.background_executor().now()));
                view.flush(cx);
            }),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(move |view, _, _, cx| {
                if view.pressed == Some(control) {
                    view.pressed = None;
                    view.motion = Some((control, false, cx.background_executor().now()));
                    view.dragging = None;
                    cx.notify();
                }
            }),
        )
        .on_click(cx.listener(move |view, event, window, cx| {
            if matches!(control, Control::Choice(..))
                && matches!(event, gpui::ClickEvent::Mouse(_))
                && !view
                    .observed
                    .probe
                    .has_pointer_room(&format!("control:{}", control.code()))
            {
                return;
            }
            view.activate(control, window, cx);
        }))
}

pub fn button(
    view: &OutputView,
    control: Control,
    label: String,
    primary: bool,
    focused: bool,
    enabled: bool,
    cx: &mut Context<OutputView>,
) -> Stateful<Div> {
    let p = &view.palette;
    let state = ButtonState {
        primary,
        focused,
        disabled: !enabled,
        hovered: view.hovered == Some(control),
        pressed: view.hovered == Some(control) && view.pressed == Some(control),
        ..Default::default()
    };
    let base = div()
        .debug_selector(move || format!("op4-control-{control:?}"))
        .flex_none()
        .h(px(crate::controls::button_height(view.scale.body)))
        .px(view.scale.px(crate::controls::BUTTON_PAD))
        .flex()
        .items_center()
        .text_size(px(view.scale.body))
        .map(|base| crate::controls::center_control_label(base, px(view.scale.body)))
        .child(label.clone());
    let button = wire(view, control, enabled, base, cx);
    let button = crate::controls::dialog_button(button, p.controls, p.radius, state);
    crate::accessibility::button(button, label, None, enabled)
        .when(focused && enabled, |button| button.aria_active_descendant())
}

pub(super) fn caption(view: &OutputView, label: &str) -> (SharedString, f32) {
    use crate::g2::status_feedback::caption::{heading_for, tracking_for};
    let language = view.catalog.language();
    (
        heading_for(label, language).into(),
        tracking_for(language) * view.scale.caption / 12.,
    )
}

pub fn named_enabled(
    view: &OutputView,
    label: String,
    control: impl IntoElement,
    enabled: bool,
) -> Div {
    let (text, track) = caption(view, &label);
    div()
        .flex()
        .flex_col()
        .gap(view.scale.px(5.))
        .child(Tracked {
            text,
            size: view.scale.caption,
            line: view.scale.body,
            track,
            ink: if enabled {
                view.palette.muted
            } else {
                view.palette.controls.disabled_ink
            },
        })
        .child(control)
}

pub fn field(
    view: &OutputView,
    focus: Focus,
    value: String,
    placeholder: String,
    enabled: bool,
    cx: &mut Context<OutputView>,
) -> Stateful<Div> {
    let p = &view.palette;
    let focused = enabled && view.paints_focus(focus);
    let field = div()
        .debug_selector(move || format!("op4-control-Field({focus:?})"))
        .h(px(crate::controls::button_height(view.scale.body)))
        .pl(view.scale.px(10.))
        .pr(view.scale.px(9.))
        .flex()
        .items_center()
        .overflow_hidden()
        .text_size(px(view.scale.body))
        .text_color(if !enabled {
            p.controls.disabled_ink
        } else if value.is_empty() {
            p.controls.control_ink
        } else {
            p.foreground
        });
    let field = crate::controls::text_field(field, p.controls, p.radius, focused);
    let centered = |text| {
        crate::controls::center_control_label(
            div().debug_selector(move || format!("op4-static-value-{focus:?}")),
            px(view.scale.body),
        )
        .child(text)
    };
    let key = match focus {
        Focus::Copies => "copies",
        Focus::Pages => "pages",
        Focus::Columns => "columns",
        Focus::Name => "name",
        _ => {
            return wire(
                view,
                Control::Field(focus),
                enabled,
                field.child(centered(value)),
                cx,
            );
        }
    };
    let label = view.catalog.tr(&format!("dialogs.output.{key}"));
    if enabled
        && view.editor.owner == Some(focus)
        && let Some(face) = &view.editor.face
    {
        let input = crate::g2::file_ops::field::mount_centered(
            cx.entity(),
            div().flex_1().min_w_0().h_full(),
            face,
            None,
        );
        let field = field
            .relative()
            .when(value.is_empty() && !placeholder.is_empty(), |field| {
                field.child(
                    div()
                        .absolute()
                        .left(view.scale.px(9.) + px(1.))
                        .top_0()
                        .h_full()
                        .flex()
                        .items_center()
                        .text_color(p.controls.control_ink)
                        .child(centered(placeholder)),
                )
            })
            .child(input);
        return wire(view, Control::Field(focus), enabled, field, cx)
            .role(gpui::Role::TextInput)
            .aria_label(label)
            .aria_value(value)
            .when(focused, |field| field.aria_active_descendant());
    }
    let shown = if value.is_empty() {
        placeholder
    } else {
        value.clone()
    };
    wire(
        view,
        Control::Field(focus),
        enabled,
        field.child(centered(shown)),
        cx,
    )
    .role(gpui::Role::TextInput)
    .aria_label(label)
    .aria_value(value)
    .when(focused, |field| field.aria_active_descendant())
}

pub(super) const CHECK: (&str, &[u8]) = ("op4-check", br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="square" stroke-linejoin="miter"><path d="m5 12 4 4L19 6"/></svg>"#);

pub fn check(
    view: &OutputView,
    focus: Focus,
    label: String,
    value: bool,
    enabled: bool,
    cx: &mut Context<OutputView>,
) -> Stateful<Div> {
    let p = &view.palette;
    let focused = enabled && view.paints_focus(focus);
    let colors = p.controls;
    let box_ =
        crate::controls::checkbox_state(colors, p.radius, view.scale.px(18.), value, enabled).when(
            value,
            |shape| {
                shape.child(Glyph::svg(
                    CHECK,
                    view.scale.of(14.),
                    if enabled {
                        colors.on_accent
                    } else {
                        colors.segments.ghost_ink
                    },
                ))
            },
        );
    let row = crate::controls::dialog_checkbox_row(
        div(),
        colors,
        p.radius,
        view.scale.body / 14.,
        focused,
    )
    .debug_selector(move || format!("op4-control-Check({focus:?})"))
    .text_size(px(view.scale.body))
    .text_color(if !enabled {
        colors.disabled_ink
    } else if focused {
        colors.bright
    } else {
        colors.fg
    })
    .child(box_)
    .child(label.clone());
    let row = wire(view, Control::Check(focus), enabled, row, cx);
    let row = crate::controls::hover_row(row, colors, focused, enabled);
    let toggled = if value {
        gpui::accesskit::Toggled::True
    } else {
        gpui::accesskit::Toggled::False
    };
    crate::accessibility::checkbox(row, label, toggled, enabled)
        .when(focused, |row| row.aria_active_descendant())
}

pub(super) fn choice_label(view: &OutputView, key: &str) -> String {
    view.catalog.tr(&format!("dialogs.output.choice.{key}"))
}

pub fn choices(
    view: &OutputView,
    focus: Focus,
    labels: &[&str],
    expand: bool,
    selected: usize,
    enabled: bool,
    cx: &mut Context<OutputView>,
) -> Div {
    let p = &view.palette;
    let focused = enabled && view.paints_focus(focus);
    let hover = crate::list::hover_wash::HoverWash::on(cx);
    let track = crate::controls::SegmentedTrack {
        colors: p.controls,
        corner: p.radius,
        metrics: view.scale.segments(),
    };
    let well = track
        .well()
        .when(!expand, |well| well.flex_wrap())
        .debug_selector(move || format!("op4-well-{focus:?}"));
    let well = labels.iter().enumerate().fold(well, |well, (i, label)| {
        let current = i == selected;
        let text = choice_label(view, label);
        let item = div().text_size(px(view.scale.caption)).whitespace_nowrap();
        let item = wire(view, Control::Choice(focus, i), enabled, item, cx);
        let item = track
            .option(
                item,
                crate::controls::SegmentedTrack::label(text.clone().into(), current),
                current,
                enabled,
                hover,
            )
            .when(expand, |item| item.flex_grow(1.));
        well.child(
            crate::accessibility::button(item, text, Some(current), enabled)
                .when(current && focused, |item| item.aria_active_descendant()),
        )
    });
    crate::controls::focus_track(well, p.controls, p.radius, view.scale.body / 14., focused)
        .max_w_full()
}
