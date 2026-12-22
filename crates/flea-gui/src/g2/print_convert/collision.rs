//! Preserve the output collision reason while eliding the filename.
use super::host::OutputView;
use gpui::{div, prelude::*, px, Div, Stateful};

pub(super) fn collision_caption(
    view: &OutputView,
    name: &str,
    room: f32,
    window: &gpui::Window,
) -> String {
    let format = |name: &str| view.catalog.tr_args("dialogs.output.error.exists", &[name]);
    let fits = |text: &str| {
        crate::g2::status_feedback::caption::measure(
            text.to_owned().into(),
            window.text_style().font(),
            px(view.scale.caption),
            px(0.),
            window,
        ) <= room
    };
    let full = format(name);
    if fits(&full) {
        return full;
    }
    let cells = crate::row::cell_count(name);
    let mut caption = format("");
    let _ = crate::row::fit_budget(cells, cells, |budget| {
        let elided = crate::row::filename::middle_elide(name, budget, window.layout_mirrored());
        let candidate = format(&elided);
        if !fits(&candidate) {
            return false;
        }
        caption = candidate;
        true
    });
    caption
}

pub(super) fn name_error(
    view: &OutputView,
    name: &str,
    room: f32,
    window: &gpui::Window,
) -> Stateful<Div> {
    let p = &view.palette;
    view.observed.probe.attach(
        div()
            .id("op4-name-error")
            .relative()
            .debug_selector(|| "op4-name-error".into())
            .w_full()
            .h(px(view.scale.body))
            .flex_none()
            .truncate()
            .text_size(px(view.scale.caption))
            .line_height(px(view.scale.body))
            .text_color(crate::palette::small_label(p.surface, p.error_on_surface))
            .child(collision_caption(view, name, room, window)),
        "name-error",
    )
}
