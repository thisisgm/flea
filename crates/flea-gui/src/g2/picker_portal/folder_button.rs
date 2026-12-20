//! The secondary folder action shares the answer buttons' frame and type.
use super::answer_layout::Layout;
use super::answers::button;
use super::size::Size;
use super::Picker;
use crate::g2::file_ops::glyph::Glyph;
use crate::list::Palette;
#[cfg(test)]
use crate::list::{GREY_CURSOR, HOVER};
#[cfg(test)]
use crate::palette::{color, control_ink, role};
#[cfg(test)]
use flea::theme::ensure_ratio;
use flea::ui_logic_file_ops::card::ButtonState;
#[cfg(test)]
use gpui::Hsla;
use gpui::{
    accesskit::{Action, ActionData},
    div,
    prelude::*,
    px, App, Context, Div, MouseButton, Stateful, WeakEntity, Window,
};

#[cfg(test)]
const LABEL_RATIO: f64 = 7.;
const PLUS: (&str, &[u8]) = (
    "flea-picker:plus",
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round"><path d="M12 5v14M5 12h14"/></svg>"#,
);

#[cfg(test)]
#[derive(Clone, Copy)]
pub(super) struct Plate {
    pub ink: Hsla,
    pub active_frame: Hsla,
    pub hover: Hsla,
    pub press: Hsla,
}

#[cfg(test)]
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
        size: Size,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let label = self.labels.new_folder.clone()?;
        let enabled = self.can_new_folder();
        let focused = enabled && self.chrome.new_folder.is_focused(window);
        let corner = crate::compositor::corner(cx);
        let ink = if enabled {
            palette.controls.fg
        } else {
            palette.muted
        };
        let id = "picker-new-folder";
        let state = ButtonState {
            focused,
            disabled: !enabled,
            ..Default::default()
        };
        let control = button(id, (palette, size, corner), state);
        let control = crate::accessibility::button(control, label.clone(), None, enabled)
            .track_focus(&self.chrome.new_folder)
            .gap(px(layout.icon_gap))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(enabled, |button| {
                button
                    .on_a11y_action(Action::Click, folder_click(cx.entity().downgrade()))
                    .on_click(cx.listener(|picker, event: &gpui::ClickEvent, window, cx| {
                        if !event.is_keyboard() {
                            picker.open_new_folder(window, cx);
                        }
                    }))
            })
            .child(
                div()
                    .debug_selector(|| "picker-folder-icon".into())
                    .flex_none()
                    .size(px(layout.icon))
                    .child(Glyph::svg(PLUS, layout.icon, ink)),
            )
            .child(div().min_w_0().truncate().child(label));
        Some(self.chrome.probe.attach(control, id))
    }
}
