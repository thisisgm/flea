//! The shared tooltip plate and the default tooltip helper for controls.
use crate::{compositor, controls, list};
use gpui::{
    canvas, div, prelude::*, px, App, Bounds, Context, Div, Pixels, Render, SharedString, Stateful,
    Window,
};
use std::{cell::RefCell, collections::HashMap};

thread_local! {
    static ANCHORS: RefCell<HashMap<(gpui::AnyWindowHandle, String), Bounds<Pixels>>> =
        RefCell::new(HashMap::new());
}

/// The space between a band and a tooltip hanging under it.
pub(crate) const TIP_GAP: f32 = 2.;

/// A control's name on the surface plate with the muted hairline frame.
pub(crate) fn tip_plate(label: SharedString, window: &Window, cx: &App) -> Div {
    let theme = cx
        .try_global::<crate::palette::Theme>()
        .copied()
        .unwrap_or_default();
    let face = list::Typeface::for_window(window, cx);
    let metrics = list::Metrics::for_typeface(&face);
    div()
        .px(px(metrics.gap))
        .py(px(metrics.edge))
        .bg(theme.surface)
        .border_1()
        .border_color(theme.muted_frame)
        .rounded(px(controls::control_radius(
            compositor::corner(cx),
            controls::Radius::Small,
        )))
        .text_color(theme.foreground)
        .text_size(face.caption)
        .font_family(face.font.family)
        .child(label)
}

struct Tip {
    words: SharedString,
    drop: Pixels,
}

impl Render for Tip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let named = self.words.clone();
        div().pt(self.drop).child(
            tip_plate(self.words.clone(), window, cx)
                .debug_selector(move || format!("flea-tip {named}")),
        )
    }
}

/// Show `label` in Flea's standard tooltip below the positioned `control` while the pointer rests on it.
pub(crate) fn tooltip(
    control: Stateful<Div>,
    key: impl Into<String>,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    let words = label.into();
    if words.is_empty() {
        return control;
    }
    let key = key.into();
    let track = key.clone();
    control
        .child(
            canvas(
                move |bounds, window, _| {
                    ANCHORS.with(|anchors| {
                        anchors
                            .borrow_mut()
                            .insert((window.window_handle(), track.clone()), bounds);
                    });
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .tooltip(move |window, cx| {
            // GPUI hangs a tooltip one pixel under the pointer; the rest of the way clears the control.
            let bottom = ANCHORS.with(|anchors| {
                anchors
                    .borrow()
                    .get(&(window.window_handle(), key.clone()))
                    .map_or(px(0.), |bounds| bounds.bottom())
            });
            let drop = (bottom + px(TIP_GAP - 1.) - window.mouse_position().y).max(px(0.));
            let words = words.clone();
            cx.new(|_| Tip { words, drop }).into()
        })
}
