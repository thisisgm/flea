//! The existing answer row gains its leading actions without changing the IME-backed Filename.
use super::answer_layout::{Layout, FILTER_WIDTH, SPACER};
use super::drawn::Slot;
use super::size::Size;
use super::view::GAP;
use super::Picker;
use crate::g2::file_ops::glyph::{Glyph, Paint};
use crate::list::Palette;
use flea::ui_logic_file_ops::card::ButtonState;
use gpui::{div, prelude::*, px, Context, Div, MouseButton, SharedString, Stateful, Window};

// picker-filter: the trigger is as wide as the menu card it opens, with a 16 px chevron in 80% ink.
const CHEVRON: f32 = 16.;

const FILTER_INSET: f32 = 8.;
// Preserve the original answer width after dropping the perimeter frame.
const ANSWER_INSET: f32 = 1.;

impl Picker {
    pub(super) fn answer_leading(
        &mut self,
        layout: &Layout,
        palette: &Palette,
        _surface: gpui::Hsla,
        size: Size,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut row = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(size.px(GAP))
            .text_size(px(size.body))
            .children(self.folder_button(layout, palette, size, window, cx));
        if let Some(filename) = &self.filter {
            row = row
                .child(div().flex_none().w(size.px(SPACER)))
                .child(filename.clone());
        }
        if !layout.filter_above {
            row = row.children(self.filter_trigger(palette, window, cx));
        }
        row
    }

    // The caller's filter trigger, absent when the request names no filters.
    pub(super) fn filter_trigger(
        &mut self,
        palette: &Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<Div>> {
        if self.req.filters.is_empty() {
            return None;
        }
        let focused = window.is_window_active() && self.chrome.filter.is_focused(window);
        let size = Size::of(window, cx);
        let enabled = self.filter_enabled();
        let open = self.chrome.menu_view.is_some();
        let corner = crate::compositor::corner(cx);
        Some(
            self.chrome
                .probe
                .attach(div().relative(), "picker-file-type")
                .id("picker-file-type")
                .debug_selector(|| "picker-file-type".into())
                .track_focus(&self.chrome.filter)
                .w(px(FILTER_WIDTH))
                .flex_none()
                .min_w_0()
                .h(size.button_height())
                .px(size.px(FILTER_INSET) + px(ANSWER_INSET))
                .flex()
                .items_center()
                .gap(size.px(GAP))
                .text_size(px(size.body))
                .map(|button| {
                    let state = ButtonState {
                        focused,
                        disabled: !enabled,
                        pressed: open,
                        ..Default::default()
                    };
                    if open {
                        let paint = crate::controls::button_paint(palette.controls, state);
                        crate::controls::button_fill(button, corner, state, &paint)
                    } else {
                        crate::controls::dialog_button(button, palette.controls, corner, state)
                    }
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_ellipsis()
                        .child(self.filter_label()),
                )
                .child(
                    div()
                        .debug_selector(|| "picker-filter-chevron".into())
                        .w(size.px(CHEVRON))
                        .h(size.px(CHEVRON))
                        .flex_none()
                        .children(crate::g2::settings_pages::glyphs::svg("chevron-down").map(
                            |(key, data)| {
                                div()
                                    .debug_selector(|| "picker-filter-chevron-glyph".into())
                                    .child(Glyph {
                                        paint: Paint::Svg(key, data),
                                        side: size.len(CHEVRON),
                                        ink: palette.controls.bright,
                                    })
                            },
                        )),
                )
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                // Enter, Space and Down open the menu on their press in control_key; gpui's keyboard click on the release would reopen it after a pick.
                .when(enabled, |view| {
                    view.on_click(cx.listener(|picker, event: &gpui::ClickEvent, window, cx| {
                        if !event.is_keyboard() {
                            picker.open_filter(window, cx);
                        }
                    }))
                }),
        )
    }
}

// The width one line of text shapes to in the given face, the implicitWidth v0.3.12 lays its rows out by.
pub(super) fn shaped_width(
    window: &Window,
    font: &gpui::Font,
    text: SharedString,
    size: f32,
) -> f32 {
    let run = gpui::TextRun {
        len: text.len(),
        font: font.clone(),
        color: crate::palette::Theme::default().foreground,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    f32::from(
        window
            .text_system()
            .shape_line(text, px(size), &[run], None)
            .width,
    )
}

pub(super) fn button(
    id: &'static str,
    (palette, size, corner): (&Palette, Size, f32),
    state: ButtonState,
) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .relative()
        .flex_shrink_1()
        .min_w(px(crate::controls::HIT_MIN))
        .flex()
        .items_center()
        .h(size.button_height())
        .px(size.px(crate::controls::BUTTON_PAD))
        .text_size(px(size.body))
        .map(|button| crate::controls::dialog_button(button, palette.controls, corner, state))
        .when(state.disabled, |button| button.text_color(palette.muted))
}

pub(super) fn answer(
    id: &'static str,
    label: SharedString,
    state: ButtonState,
    (palette, size, corner): (&Palette, Size, f32),
    drawn: &super::drawn::Drawn,
    slot: Slot,
) -> Stateful<Div> {
    button(id, (palette, size, corner), state)
        .children(drawn.probe(slot, [1.; 4]))
        .when(!state.disabled, |button| {
            let hover = drawn.clone();
            let down = drawn.clone();
            let up = drawn.clone();
            let outside = drawn.clone();
            button
                .on_hover(move |hovered, _, _| hover.pointer(slot, Some(*hovered), None))
                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                    down.pointer(slot, None, Some(true))
                })
                .on_mouse_up(MouseButton::Left, move |_, _, _| {
                    up.pointer(slot, None, Some(false))
                })
                .on_mouse_up_out(MouseButton::Left, move |_, _, _| {
                    outside.pointer(slot, None, Some(false))
                })
        })
        .child(crate::controls::center_control_label(
            div().min_w_0().truncate().child(label),
            px(size.body),
        ))
}
