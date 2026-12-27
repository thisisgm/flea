//! Docked and overlay sidebars share one keyboard stop. The overlay's stop
//! stays zero-sized so only the rail's edge and body receive pointer presses.
use super::Geometry;
use crate::{
    accessibility::{query, text},
    state::Shell,
};
use gpui::{div, prelude::*, px, Bounds, Context, Div, FocusHandle, Stateful, Window};

pub(in crate::window) fn place(
    geometry: &Geometry,
    focus: &FocusHandle,
    view: impl IntoElement,
    editor: Option<Stateful<Div>>,
) -> Div {
    let stop = |base: Div| {
        base.id("places-stop")
            .role(gpui::Role::Group)
            .track_focus(focus)
            .children(editor)
    };
    let root = geometry.rail.element();
    if geometry.rail_overlay {
        root.child(stop(div().absolute().size_0())).child(view)
    } else {
        root.child(
            stop(div().size_full())
                .on_any_mouse_down(super::keep_the_keys)
                .child(view),
        )
    }
}

impl Shell {
    pub(crate) fn rail_editor(
        &self,
        geometry: &Geometry,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        if !window.is_a11y_active() || !self.dual_focus.rail.is_focused(window) {
            return None;
        }
        let owner = &self.rail.as_ref()?.places;
        let producer = owner.read(cx);
        let model = producer.model.borrow();
        let index = model
            .renaming
            .filter(|_| model.focused && model.editor.editing)?;
        let row = producer.laid.borrow();
        let bounds = row.row(index)?.editor.map(|rect| {
            Bounds::new(
                gpui::point(px(rect.x - geometry.rail.x), px(rect.y - geometry.rail.y)),
                gpui::size(px(rect.width), px(rect.height)),
            )
        });
        let field = query::slot(
            model.editor.generation,
            self.locale.catalog.tr("keys.action.rename"),
            bounds,
        );
        Some(text::bind(
            field,
            &model.editor,
            owner,
            |producer, request, _| request.apply(&mut producer.model.borrow_mut().editor),
        ))
    }
}
