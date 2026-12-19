//! The existing answer row gains its leading actions without changing the IME-backed Filename.
use super::drawn::Slot;
use super::filename::WIDTH as FIELD;
use super::size::Size;
use super::view::{BUTTON_HEIGHT, BUTTON_SIDE, GAP, SIDE};
use super::Picker;
use crate::g2::file_ops::glyph::{Glyph, Paint};
use crate::list::{Palette, GREY_CURSOR, HOVER};
use gpui::{div, prelude::*, px, Context, Div, MouseButton, SharedString, Stateful, Window};

// picker-filter: the trigger is as wide as the menu card it opens, with a 16 px chevron in 80% ink.
const FILTER_WIDTH: f32 = flea::ui_logic_context_menus::fit::MENU_W;
const CHEVRON: f32 = 16.;
const CHEVRON_INK: f32 = 0.8;
const FILTER_INSET: f32 = 8.;
// DialogButton.qml dims refused buttons to 55%; the trigger shares it and hover lays the 8% wash.
const REFUSED: f32 = 0.55;
// A DialogButton's 1 px frame, outside its text padding.
const FRAME: f32 = 1.;
// picker-save's spacer after New Folder…, so 24 px stand between it and the label.
const SPACER: f32 = 6.;

impl Picker {
    pub(super) fn answer_leading(
        &mut self,
        palette: &Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let size = Size::of(window, cx);
        let mut row = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(size.px(GAP))
            .text_size(px(size.body));
        if flea::ui_logic_picker_portal::saving(&self.req) {
            let enabled = self.can_new_folder();
            let focused = enabled && self.chrome.new_folder.is_focused(window);
            let hover_wash = palette.foreground.opacity(HOVER);
            let press_wash = palette.foreground.opacity(GREY_CURSOR);
            row = row.child(
                self.chrome
                    .probe
                    .attach(div().relative(), "picker-new-folder")
                    .id("picker-new-folder")
                    .debug_selector(|| "picker-new-folder".into())
                    .track_focus(&self.chrome.new_folder)
                    .flex_none()
                    .h(size.px(BUTTON_HEIGHT))
                    .px(size.px(BUTTON_SIDE))
                    .flex()
                    .items_center()
                    .rounded(px(crate::compositor::corner(cx)))
                    .border_1()
                    .border_color(if focused {
                        palette.foreground
                    } else {
                        crate::presentation::frames::Frames::from_palette(palette, 0.).ink
                    })
                    .text_color(if enabled {
                        palette.foreground
                    } else {
                        palette.muted
                    })
                    .when(!enabled, |button| button.opacity(REFUSED))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .when(enabled, |button| {
                        button
                            .hover(move |view| view.bg(hover_wash))
                            .active(move |view| view.bg(press_wash))
                            .on_click(cx.listener(|picker, _, window, cx| {
                                picker.open_new_folder(window, cx)
                            }))
                    })
                    .child(self.locale.catalog.tr("picker.browser.new_folder")),
            );
            row = row.child(div().flex_none().w(size.px(SPACER)));
        }
        row = row.children(self.filter.clone());
        if !self.filter_stacks(window, cx) {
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
        let focused = self.chrome.filter.is_focused(window);
        let size = Size::of(window, cx);
        let enabled = self.filter_enabled();
        let open = self.chrome.menu_view.is_some();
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
                .h(size.px(BUTTON_HEIGHT))
                .px(size.px(FILTER_INSET))
                .flex()
                .items_center()
                .gap(size.px(GAP))
                .text_size(px(size.body))
                .rounded(px(crate::compositor::corner(cx)))
                .when(!enabled, |view| view.opacity(REFUSED))
                .when(enabled, |view| {
                    let pressed = palette.foreground.opacity(GREY_CURSOR);
                    if open {
                        view.bg(pressed)
                    } else {
                        view.hover(|view| view.bg(palette.foreground.opacity(HOVER)))
                            .active(|view| view.bg(pressed))
                    }
                })
                .border_1()
                .border_color(if focused {
                    palette.accent
                } else {
                    crate::presentation::frames::Frames::from_palette(palette, 0.).ink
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
                                        ink: palette.foreground.opacity(CHEVRON_INK),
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

    // A save row too narrow for the whole 300 px field, the trigger and the answers moves the trigger up, as v0.3.12 does.
    pub(super) fn filter_stacks(&self, window: &Window, cx: &gpui::App) -> bool {
        if !flea::ui_logic_picker_portal::saving(&self.req) || self.req.filters.is_empty() {
            return false;
        }
        // The buttons and label draw in the root's live typeface, never the window's default text style.
        let font = crate::list::Typeface::for_window(window, cx).font;
        let size = Size::of(window, cx);
        let button = |text: SharedString| {
            shaped_width(window, &font, text, size.body) + 2. * (size.len(BUTTON_SIDE) + FRAME)
        };
        let catalog = &self.locale.catalog;
        let label: SharedString = catalog.tr("picker.browser.save_as").to_uppercase().into();
        let tracking = crate::g2::status_feedback::caption::tracking_for(catalog.language());
        let label = crate::g2::status_feedback::caption::measure(
            label,
            font.clone(),
            px(size.caption),
            px(tracking),
            window,
        );
        let gap = size.len(GAP);
        let need = 2. * size.len(SIDE)
            + button(catalog.tr("picker.browser.new_folder").into())
            + gap
            + size.len(SPACER)
            + gap
            + label
            + gap
            + FIELD
            + gap
            + FILTER_WIDTH
            + gap
            + button(self.labels.cancel.clone())
            + gap
            + button(self.answer_label());
        need > f32::from(window.viewport_size().width)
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

// DialogButton.qml: the default answer carries a 14% accent wash.
const WASH: f32 = 0.14;

// DialogButton's recipe: every button framed, the default an accent frame on the wash; a refused default loses both.
pub(super) fn answer(
    id: &'static str,
    label: SharedString,
    default: bool,
    available: bool,
    (palette, size): (&Palette, Size),
    drawn: &super::drawn::Drawn,
    slot: Slot,
) -> Stateful<Div> {
    let lit = default && available;
    div()
        .id(id)
        .debug_selector(move || id.into())
        .relative()
        .children(drawn.probe(slot, [1.; 4]))
        .when(available, |button| {
            let hover = drawn.clone();
            let down = drawn.clone();
            let up = drawn.clone();
            let outside = drawn.clone();
            let wash = |opacity| {
                if lit {
                    palette.accent.opacity(WASH + opacity)
                } else {
                    palette.foreground.opacity(opacity)
                }
            };
            button
                .hover(|view| view.bg(wash(HOVER)))
                .active(|view| view.bg(wash(GREY_CURSOR)))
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
        .flex_none()
        .flex()
        .items_center()
        .h(size.px(BUTTON_HEIGHT))
        .px(size.px(BUTTON_SIDE))
        .text_size(px(size.body))
        .text_color(if available {
            palette.foreground
        } else {
            palette.muted
        })
        .border_1()
        .border_color(if lit {
            palette.accent_frame
        } else {
            crate::presentation::frames::Frames::from_palette(palette, 0.).ink
        })
        .when(lit, |button| button.bg(palette.accent.opacity(WASH)))
        .when(!available, |button| button.opacity(REFUSED))
        .child(label)
}
