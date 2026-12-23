//! New File draws its name field and buttons in the shared card, as Copy To does, with v0.3.12's status line under the field.
use super::{
    geometry::Metrics,
    model::CopyFocus,
    press::Press,
    view::{button, caption, state, Scene},
};
use flea::ui_logic_file_ops::card::{self, Kind};
use gpui::{div, prelude::*, px, Div};

pub(super) fn card(
    scene: &Scene,
    window: (f32, f32),
    name: &str,
    focus: Option<CopyFocus>,
    busy: bool,
    error: &str,
) -> Div {
    let (palette, catalog) = (scene.palette, scene.catalog);
    let m = Metrics::new(scene.typeface);
    let in_field = focus == Some(CopyFocus::Field);
    // The name opens selected on the solid accent; an empty name shows only the caret.
    let field_label = catalog.tr("jobs.newfile.field");
    let field = div()
        .debug_selector(|| "op1-field".into())
        .h(px(m.button))
        .px(px(m.button_pad + card::BORDER))
        .py(px(card::BORDER))
        .flex()
        .items_center()
        .gap(px(m.field_gap));
    let field = crate::controls::text_field(field, palette.controls, palette.radius, in_field);
    let field = scene.track(field.relative(), "newfile-field", name.to_owned());
    let field = match &scene.copy_field {
        Some(view) => super::field::mount_named(
            view.clone(),
            field,
            scene.typeface,
            Some((field_label.clone(), in_field)),
        )
        .into_any_element(),
        None => field.into_any_element(),
    };
    let tracked = crate::g2::status_feedback::caption::Tracked::caption(
        &field_label,
        catalog.language(),
        scene.typeface.font.clone(),
        px(m.caption),
        px(m.label_line),
        palette.muted,
    );
    let label = div()
        .flex()
        .debug_selector(|| "op1-field-label".into())
        .mb(px(m.label_gap))
        .child(
            div()
                .debug_selector(|| "op1-field-label-text".into())
                .child(tracked),
        );
    let mut body = vec![div()
        .flex()
        .flex_col()
        .child(label)
        .child(field)
        .into_any_element()];
    // The refusal's sentence in the error role, or the working note while create is out; nothing otherwise.
    let description = if !error.is_empty() {
        body.push(caption(scene, error.into(), palette.error_on_surface).into_any_element());
        error.to_owned()
    } else if busy {
        let working = catalog.tr("jobs.newfile.working");
        body.push(caption(scene, working.clone(), palette.muted).into_any_element());
        working
    } else {
        String::new()
    };
    let buttons = vec![
        button(
            scene,
            Press::NewFileCancel,
            catalog.tr("jobs.button.cancel"),
            state(false, focus == Some(CopyFocus::Cancel), false, busy),
        ),
        button(
            scene,
            Press::NewFileConfirm,
            catalog.tr("jobs.newfile.create"),
            state(
                true,
                focus == Some(CopyFocus::Confirm),
                false,
                busy || name.is_empty(),
            ),
        ),
    ];
    let title = catalog.tr("jobs.newfile.title");
    super::view::shell_described(
        scene,
        Kind::NewFile,
        window,
        title,
        &description,
        body,
        buttons,
    )
}
