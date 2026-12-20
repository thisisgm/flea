//! The existing card button grammar, checkboxes and named fields, with no local palette.
use super::{host::OutputView, model::Focus};
use crate::g2::file_ops::glyph::{Glyph, Tracked};
use flea::ui_logic_file_ops::card::{self, ButtonState};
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
        .on_click(cx.listener(move |view, _, window, cx| view.activate(control, window, cx)))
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
        .h(view.scale.px(card::BUTTON_HEIGHT))
        .px(view.scale.px(10.))
        .flex()
        .items_center()
        .text_size(px(view.scale.body))
        .child(label.clone());
    let button = wire(view, control, enabled, base, cx);
    let button = crate::controls::dialog_button(button, p.controls, p.radius, state);
    crate::accessibility::button(button, label, None, enabled)
        .when(focused && enabled, |button| button.aria_active_descendant())
}

pub fn named_enabled(
    view: &OutputView,
    label: String,
    control: impl IntoElement,
    enabled: bool,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(view.scale.px(5.))
        .child(Tracked {
            text: label.to_uppercase().into(),
            size: view.scale.caption,
            line: view.scale.body,
            track: view.scale.caption / 10.,
            ink: view.palette.muted.opacity(if enabled { 1. } else { 0.55 }),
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
    let focused = enabled && view.model.focus == Some(focus);
    let field = div()
        .debug_selector(move || format!("op4-control-Field({focus:?})"))
        .h(view.scale.px(card::BUTTON_HEIGHT))
        .pl(view.scale.px(10.))
        .pr(view.scale.px(9.))
        .flex()
        .items_center()
        .overflow_hidden()
        .text_size(px(view.scale.body))
        .text_color(if value.is_empty() {
            p.controls.control_ink
        } else {
            p.foreground
        })
        .opacity(if enabled { 1. } else { 0.55 });
    let field = crate::controls::text_field(field, p.controls, p.radius, focused);
    let key = match focus {
        Focus::Copies => "copies",
        Focus::Pages => "pages",
        Focus::Columns => "columns",
        Focus::Name => "name",
        _ => return wire(view, Control::Field(focus), enabled, field.child(value), cx),
    };
    let label = view.catalog.tr(&format!("dialogs.output.{key}"));
    if enabled
        && view.editor.owner == Some(focus)
        && let Some(face) = &view.editor.face
    {
        let input =
            crate::g2::file_ops::field::mount(cx.entity(), div().flex_1().min_w_0().h_full(), face);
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
                        .child(placeholder),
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
    wire(view, Control::Field(focus), enabled, field.child(shown), cx)
        .role(gpui::Role::TextInput)
        .aria_label(label)
        .aria_value(value)
        .when(focused, |field| field.aria_active_descendant())
}

pub fn check(
    view: &OutputView,
    focus: Focus,
    label: String,
    value: bool,
    enabled: bool,
    cx: &mut Context<OutputView>,
) -> Stateful<Div> {
    const CHECK: (&str, &[u8]) = ("op4-check", br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="square" stroke-linejoin="miter"><path d="m5 12 4 4L19 6"/></svg>"#);
    let p = &view.palette;
    let focused = enabled && view.model.focus == Some(focus);
    let colors = p.controls;
    let box_ = crate::controls::checkbox(colors, p.radius, view.scale.px(18.), value)
        .when(value, |shape| {
            shape.child(Glyph::svg(CHECK, view.scale.of(14.), colors.on_accent))
        });
    let row = div()
        .debug_selector(move || format!("op4-control-Check({focus:?})"))
        .flex()
        .items_center()
        .gap(px(8.))
        .pl(px(10.))
        .pr(px(8.))
        .py(px(5.))
        .text_size(px(view.scale.body))
        .text_color(if focused { colors.bright } else { colors.fg })
        .opacity(if enabled { 1. } else { 0.55 })
        .child(box_)
        .child(label.clone());
    let row = crate::controls::focus_row(row, colors, p.radius, focused);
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

pub fn choices(
    view: &OutputView,
    focus: Focus,
    labels: &[&str],
    selected: usize,
    enabled: bool,
    cx: &mut Context<OutputView>,
) -> Div {
    let p = &view.palette;
    let focused = enabled && view.model.focus == Some(focus);
    let track = crate::controls::SegmentedTrack {
        colors: p.controls,
        corner: p.radius,
    };
    let well = labels
        .iter()
        .enumerate()
        .fold(track.well(), |well, (i, label)| {
            let current = i == selected;
            let text = view.catalog.tr(&format!("dialogs.output.choice.{label}"));
            let item = div()
                .text_size(px(view.scale.body))
                .whitespace_nowrap()
                .opacity(if enabled { 1. } else { 0.55 })
                .child(text.clone());
            let item = wire(view, Control::Choice(focus, i), enabled, item, cx);
            let item = track.option(item, current, enabled);
            well.child(
                crate::accessibility::button(item, text, Some(current), enabled)
                    .when(current && focused, |item| item.aria_active_descendant()),
            )
        });
    let row = div()
        .id(("op4-choice-row", focus as usize))
        .flex()
        .items_center()
        .pl(px(10.))
        .pr(px(8.))
        .py(px(5.))
        .child(well);
    let row = crate::controls::focus_row(row, p.controls, p.radius, focused);
    div().child(crate::controls::hover_row(
        row, p.controls, focused, enabled,
    ))
}
