//! The secondary folder action shares the answer buttons' frame and type.
use super::answer_layout::Layout;
use super::answers::button;
use super::size::Size;
use super::Picker;
use crate::g2::file_ops::glyph::{Glyph, Paint};
use crate::list::Palette;
use crate::palette::{color, role, BACKDROP_LIMITS};
use flea::theme::{ensure_ratio, ratio};
use gpui::{div, prelude::*, px, Context, Div, Hsla, MouseButton, Stateful, Window};

const LABEL_RATIO: f64 = 7.;
const PLATE_RATIO: f64 = 1.45;

#[derive(Clone, Copy)]
pub(super) struct Plate {
    pub ink: Hsla,
    pub rest: Hsla,
    pub hover: Hsla,
    pub press: Hsla,
}

impl Plate {
    pub fn new(surface: Hsla, foreground: Hsla) -> Self {
        // Theme changes invalidate the last set of contrast adjustments.
        type Cached = Option<((Hsla, Hsla), Plate)>;
        thread_local! {
            static LAST: std::cell::Cell<Cached> = const { std::cell::Cell::new(None) };
        }
        let key = (surface, foreground);
        if let Some((previous, plate)) = LAST.get()
            && previous == key
        {
            return plate;
        }
        let plate = Self::resolve(surface, foreground);
        LAST.set(Some((key, plate)));
        plate
    }

    fn resolve(surface: Hsla, foreground: Hsla) -> Self {
        let ground = color(surface).quantized();
        let [dark, light] = BACKDROP_LIMITS;
        let edge = if ratio(dark, ground) > ratio(light, ground) {
            dark
        } else {
            light
        };
        let depth = ratio(edge, ground);
        // On a mid-tone surface move the plate away from the ink to leave room for the label.
        let reverse = depth < LABEL_RATIO * 1.8;
        let (rest, hover, press) = if reverse {
            let target = (depth * PLATE_RATIO).max(LABEL_RATIO);
            let plate = |lift| ensure_ratio(ground, edge, target + lift);
            (plate(0.), plate(1.), plate(2.))
        } else {
            let plate = |lift| ensure_ratio(ground, ground, lift);
            (plate(PLATE_RATIO), plate(1.6), plate(1.75))
        };
        let weakest = if reverse { rest } else { press };
        let ink = ensure_ratio(color(foreground).quantized(), weakest, LABEL_RATIO);
        Self {
            ink: role(ink),
            rest: role(rest),
            hover: role(hover),
            press: role(press),
        }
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
        let plate = Plate::new(surface, palette.foreground);
        let ink = if enabled { plate.ink } else { palette.muted };
        let id = "picker-new-folder";
        let control = button(id, palette, size, enabled)
            .track_focus(&self.chrome.new_folder)
            .rounded(px(crate::compositor::corner(cx)))
            .gap(px(layout.icon_gap))
            .text_color(ink)
            .when(focused, |button| button.border_color(ink))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(enabled, |button| {
                button
                    .bg(plate.rest)
                    .hover(|view| view.bg(plate.hover))
                    .active(|view| view.bg(plate.press))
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
