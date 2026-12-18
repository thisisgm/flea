//! Permanent deletion keeps Cancel as its default and marks the irreversible action.
use super::model::Dialog;
use super::press::Press;
use super::view::{button, caption, sentence, shell, state, Scene};
use flea::i18n::I18n;
use flea::ui_logic_file_ops::{
    card::{ButtonState, Kind},
    trash,
};
use gpui::{prelude::*, Div};

// The Delete card's title: the oracle's own while a menu refresh is out, the review's otherwise.
pub(crate) fn delete_title(catalog: &I18n, review: &trash::Review, busy: bool) -> String {
    if busy {
        catalog.tr("jobs.delete.busy_title")
    } else {
        trash::confirm_title(catalog, review)
    }
}

// The Delete card's body sentence: the working note while a menu refresh is out, the reviewed facts otherwise.
pub(crate) fn delete_body(
    catalog: &I18n,
    review: &trash::Review,
    scope: trash::Scope,
    busy: bool,
) -> String {
    if busy {
        catalog.tr("jobs.working")
    } else {
        trash::confirm_body(catalog, review, scope)
    }
}

fn delete_state(button: trash::Button, focus: trash::Button, disabled: bool) -> ButtonState {
    state(
        false,
        button == focus,
        button == trash::Button::Delete,
        disabled,
    )
}

pub(super) fn draw(dialog: &Dialog, emptying: bool, scene: &Scene, window: (f32, f32)) -> Div {
    let (palette, catalog) = (scene.palette, scene.catalog);
    let Dialog::Delete {
        review,
        scope,
        focus,
        busy,
        ..
    } = dialog
    else {
        unreachable!()
    };
    let enabled = !busy && trash::delete_enabled(review, emptying);
    // A menu's refresh shows the working note in place of the reviewed facts, as v0.3.12 does.
    let body = if *busy {
        vec![caption(
            scene,
            delete_body(catalog, review, *scope, true),
            palette.muted,
        )
        .into_any_element()]
    } else {
        vec![sentence(delete_body(catalog, review, *scope, false)).into_any_element()]
    };
    // While a menu refresh is out only Cancel is drawn, under the oracle's own title, as v0.3.12 does.
    let shown: &[trash::Button] = if *busy {
        &[trash::Button::Cancel]
    } else {
        &trash::BUTTONS
    };
    let buttons = shown
        .iter()
        .map(|b| {
            let disabled = *b == trash::Button::Delete && !enabled;
            button(
                scene,
                Press::Delete(*b),
                catalog.tr(b.label_key(review.all)),
                delete_state(*b, *focus, disabled),
            )
        })
        .collect();
    shell(
        scene,
        Kind::Delete,
        window,
        delete_title(catalog, review, *busy),
        body,
        buttons,
    )
}

#[test]
fn permanent_delete_keeps_cancel_secondary_and_focused_by_default() {
    use trash::Button::{Cancel, Delete};
    let cancel = delete_state(Cancel, trash::PRIMARY, false);
    let delete = delete_state(Delete, trash::PRIMARY, false);
    assert!(cancel.focused && !cancel.primary && !cancel.destructive);
    assert!(!delete.focused && delete.destructive);
    assert!(delete_state(Delete, Delete, true).disabled);
}
