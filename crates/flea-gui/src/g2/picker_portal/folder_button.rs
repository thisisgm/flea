//! The secondary folder action shares the answer buttons' frame and type.
use super::answer_layout::Layout;
use super::answers::button;
use super::size::Size;
use super::Picker;
use crate::g2::file_ops::glyph::{Glyph, Paint};
use crate::list::{Palette, GREY_CURSOR, HOVER};
use crate::palette::{color, control_ink, role};
use flea::theme::ensure_ratio;
use gpui::{
    accesskit::{Action, ActionData},
    div,
    prelude::*,
    px, App, Context, Div, Hsla, MouseButton, Stateful, WeakEntity, Window,
};

const LABEL_RATIO: f64 = 7.;

#[derive(Clone, Copy)]
pub(super) struct Plate {
    pub ink: Hsla,
    pub active_frame: Hsla,
    pub hover: Hsla,
    pub press: Hsla,
}

impl Plate {
    pub fn new(surface: Hsla, foreground: Hsla, frame: Hsla) -> Self {
        // Theme changes invalidate the last set of contrast adjustments.
        type Cached = Option<((Hsla, Hsla, Hsla), Plate)>;
        thread_local! {
            static LAST: std::cell::Cell<Cached> = const { std::cell::Cell::new(None) };
        }
        let key = (surface, foreground, frame);
        if let Some((previous, plate)) = LAST.get()
            && previous == key
        {
            return plate;
        }
        let plate = Self::resolve(surface, foreground, frame);
        LAST.set(Some((key, plate)));
        plate
    }

    fn resolve(surface: Hsla, foreground: Hsla, frame: Hsla) -> Self {
        let ground = color(surface).quantized();
        let foreground = color(foreground).quantized();
        // Match Cancel's bare surface and washes. The pressed fill is closest to the ink.
        let wash = |opacity: f32| ground.mix(foreground, opacity.into()).quantized();
        let press = wash(GREY_CURSOR);
        Self {
            ink: role(ensure_ratio(foreground, press, LABEL_RATIO)),
            active_frame: control_ink(role(press), frame),
            hover: role(wash(HOVER)),
            press: role(press),
        }
    }
}

pub(super) fn folder_click(
    picker: WeakEntity<Picker>,
) -> impl Fn(Option<&ActionData>, &mut Window, &mut App) {
    move |_, window, cx| {
        let _ = picker.update(cx, |picker, cx| picker.open_new_folder(window, cx));
    }
}

impl Picker {
    pub(super) fn folder_button(
        &self,
        layout: &Layout,
        palette: &Palette,
        surface: Hsla,
        size: Size,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let label = self.labels.new_folder.clone()?;
        let enabled = self.can_new_folder();
        let focused = enabled && self.chrome.new_folder.is_focused(window);
        let plate = Plate::new(surface, palette.foreground, palette.muted_frame);
        let ink = if enabled { plate.ink } else { palette.muted };
        let id = "picker-new-folder";
        let control = button(id, palette, size, enabled);
        let control = crate::accessibility::button(control, label.clone(), None, enabled)
            .track_focus(&self.chrome.new_folder)
            .rounded(px(crate::compositor::corner(cx)))
            .gap(px(layout.icon_gap))
            .text_color(ink)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(enabled, |button| {
                let active_frame = if focused { ink } else { plate.active_frame };
                button
                    .when(focused, |view| view.border_color(ink))
                    .on_a11y_action(Action::Click, folder_click(cx.entity().downgrade()))
                    .hover(|view| view.bg(plate.hover).border_color(active_frame))
                    .active(|view| view.bg(plate.press).border_color(active_frame))
                    .on_click(cx.listener(|picker, event: &gpui::ClickEvent, window, cx| {
                        if !event.is_keyboard() {
                            picker.open_new_folder(window, cx);
                        }
                    }))
            })
            .children(
                crate::g2::settings_pages::glyphs::svg("folder-plus").map(|(key, data)| {
                    div()
                        .debug_selector(|| "picker-folder-icon".into())
                        .flex_none()
                        .size(px(layout.icon))
                        .child(Glyph {
                            paint: Paint::Svg(key, data),
                            side: layout.icon,
                            ink,
                        })
                }),
            )
            .child(div().min_w_0().truncate().child(label));
        Some(self.chrome.probe.attach(control, id))
    }
}
