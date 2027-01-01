//! The shared clear button for Settings search fields.
use crate::g2::settings_pages::input::Host;
use gpui::{prelude::*, Context, Div, Stateful};

// Keep the clear target on the same editable host as the field.
pub(crate) fn clear_button<T: Host>(
    control: Stateful<Div>,
    host: &T,
    cx: &Context<T>,
    clear: fn(&mut T, &mut Context<T>),
) -> Stateful<Div> {
    let label = host.input_catalog().tr("jobs.button.dismiss");
    let enabled = can_clear(host);
    crate::controls::tooltip(
        crate::accessibility::button(control.relative(), label.clone(), None, enabled),
        label.clone(),
        label,
    )
    .cursor(gpui::CursorStyle::Arrow)
    .when(enabled, |button| {
        button.on_click(cx.listener(move |view, _, _, cx| {
            if can_clear(view) {
                clear(view, cx);
            }
            cx.stop_propagation();
        }))
    })
}

fn can_clear(host: &impl Host) -> bool {
    !host.editor().retired
        && host
            .draft()
            .is_some_and(|query| !query.is_empty() || !host.editor().entry.text.is_empty())
}
